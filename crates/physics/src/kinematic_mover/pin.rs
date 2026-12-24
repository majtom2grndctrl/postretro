//! Host pin test: whether a mover's next course pins a player pawn or a living
//! agent against static geometry or another mover, and the yield every policy
//! but `crush` answers a pin with.
//! See: context/lib/movement.md §6 · context/lib/networking.md §Current contract

use std::collections::{HashMap, HashSet};

use glam::Vec3;
use parry3d::shape::Capsule;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::health::is_quiescent;
use postretro_entities::{
    BlockPolicy, ComponentKind, ComponentValue, EntityId, EntityRegistry, KinematicMoverComponent,
    Transform,
};
use postretro_foundation::{GroundRef, PlayerMovementComponent};

use super::MoverEventKind;
use super::blocking::{
    AgentMoverPair, MoverBlockingState, effective_block_policy, pose_has_motion,
};
use crate::collision::moving::{
    MoverCollider, MoverPose, MoverPoseSource, cast_capsule_against_movers,
    deepest_mover_penetration, deepest_mover_push_penetration, point_inside_mover,
};
use crate::collision::{
    CollisionCapsule, CollisionWorld, MAP_UNIT_METRES, MovingBody, SKIN_DISTANCE,
};
use crate::movement::carry_ground_for;

/// A body as the pin test reads it: a player pawn, a living agent or, for
/// `crush` alone, a corpse.
#[derive(Debug, Clone, Copy)]
pub(super) struct PawnBody {
    pub(super) entity: EntityId,
    pub(super) position: Vec3,
    pub(super) capsule: Capsule,
    /// What stops it: the settled dead pass blocking volumes.
    pub(super) kind: MovingBody,
    /// Live ground, which the reactive rider exemption reads.
    pub(super) ground: GroundRef,
    /// The ground the next movement tick carries this body with.
    pub(super) carry_ground: GroundRef,
    /// An agent, not a player pawn: steering hears of its yields, and a
    /// crusher that swallows it whole still counts as pinning it.
    pub(super) agent: bool,
}

/// A body the mover's previewed course pins, and the direction the mover
/// drives it: the carry for a rider, the push for any other body.
#[derive(Debug, Clone, Copy)]
pub(super) struct PinnedBody {
    pub(super) entity: EntityId,
    pub(super) agent: bool,
    pub(super) direction: Vec3,
    pub(super) rider: bool,
}

/// Fill `bodies` with every body the pass and the pin test consider: player
/// pawns, then living agents, then corpses. Returns how many precede the
/// corpses: the slice that can stop, reverse or hold a mover, which liveness
/// fixes here for the whole pass. A held agent is out of the world altogether,
/// as steering treats it.
pub(super) fn collect_bodies(registry: &EntityRegistry, bodies: &mut Vec<PawnBody>) -> usize {
    bodies.clear();
    bodies.extend(
        registry
            .iter_with_kind(ComponentKind::PlayerMovement)
            .filter_map(|(entity, _)| {
                if registry.is_inventory_owned(entity) {
                    return None;
                }
                let movement = registry
                    .get_component::<PlayerMovementComponent>(entity)
                    .ok()?;
                let transform = registry.get_component::<Transform>(entity).ok()?;
                Some(PawnBody {
                    entity,
                    position: transform.position,
                    capsule: Capsule::new_y(movement.capsule.half_height, movement.capsule.radius),
                    kind: MovingBody::Player,
                    ground: movement.ground,
                    carry_ground: carry_ground_for(&movement.movement_state, movement.ground),
                    agent: false,
                })
            }),
    );
    let agents = |quiescent: bool| {
        registry
            .iter_with_kind(ComponentKind::Agent)
            .filter_map(move |(entity, value)| {
                if registry.is_inventory_owned(entity)
                    || is_quiescent(registry, entity) != quiescent
                {
                    return None;
                }
                let ComponentValue::Agent(agent) = value else {
                    return None;
                };
                agent_body(registry, entity, agent)
            })
    };
    bodies.extend(agents(false));
    let living = bodies.len();
    bodies.extend(agents(true));
    living
}

fn agent_body(
    registry: &EntityRegistry,
    entity: EntityId,
    agent: &AgentComponent,
) -> Option<PawnBody> {
    let transform = registry.get_component::<Transform>(entity).ok()?;
    Some(PawnBody {
        entity,
        position: transform.position,
        capsule: Capsule::new_y(agent.half_height(), agent.radius),
        kind: npc_body_kind(registry, entity),
        ground: agent.ground,
        carry_ground: agent.ground,
        agent: true,
    })
}

/// What stops an NPC's body: once its death has settled, no blocking volume
/// does. A downed one can get up again, so volumes still hold it.
pub fn npc_body_kind(registry: &EntityRegistry, npc: EntityId) -> MovingBody {
    if registry.npc_death_has_settled(npc) {
        MovingBody::Nobody
    } else {
        MovingBody::Npc
    }
}

/// One mover at one pose: a previewed course tested alone.
pub(super) struct OneMoverPose {
    pub(super) mover_id: u32,
    pub(super) pose: MoverPose,
}

impl MoverPoseSource for OneMoverPose {
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        (mover_id == self.mover_id).then_some(self.pose)
    }
}

/// The world a mover's course can pin a body against.
pub(super) struct PinWorld<'a> {
    pub(super) static_world: &'a CollisionWorld,
    pub(super) mover_colliders: &'a [MoverCollider],
    /// Every mover at its current pose; other movers are tested there.
    pub(super) mover_poses: &'a dyn MoverPoseSource,
    /// Each nearby moving mover's previewed next-tick translation, by mover
    /// id; a mover absent here is parked.
    pub(super) next_travel: &'a HashMap<u32, Vec3>,
    /// Agents that yield to one mover as a corpse does: that mover neither
    /// pins them nor reacts to touching them.
    pub(super) corpse_yields: &'a [AgentMoverPair],
}

impl PinWorld<'_> {
    /// Whether `body` has given way to `mover_id`, which then passes through it.
    pub(super) fn yields_as_corpse(&self, body: &PawnBody, mover_id: u32) -> bool {
        self.corpse_yields.contains(&(body.entity, mover_id))
    }

    /// Whether moving a `kind` body's `capsule` from `position` by `motion`
    /// meets something fixed in place that stops it, or a mover other than `mover_id`, stopping `target_distance`
    /// short of surfaces. Each other mover is swept against by the motion
    /// relative to its own previewed next-tick translation, so parts of one
    /// machine moving together never pin a rider between them. An other
    /// mover's spin is not part of that relative motion.
    fn sweep_is_blocked(
        &self,
        mover_id: u32,
        kind: MovingBody,
        position: Vec3,
        capsule: &Capsule,
        motion: Vec3,
        target_distance: f32,
    ) -> bool {
        if let Some((dir, distance)) = direction_and_length(motion)
            && self
                .static_world
                .walls(kind)
                .cast_capsule_to(position, capsule, dir, distance, target_distance)
                .is_some()
        {
            return true;
        }
        self.mover_colliders
            .iter()
            .filter(|other| other.mover_id != mover_id)
            .any(|other| {
                let Some(pose) = self.mover_poses.pose(other.mover_id) else {
                    return false;
                };
                let travel = self
                    .next_travel
                    .get(&other.mover_id)
                    .copied()
                    .unwrap_or(Vec3::ZERO);
                let Some((dir, distance)) = direction_and_length(motion - travel) else {
                    return false;
                };
                cast_capsule_against_movers(
                    std::slice::from_ref(other),
                    &OneMoverPose {
                        mover_id: other.mover_id,
                        pose,
                    },
                    position,
                    capsule,
                    dir,
                    distance,
                    target_distance,
                )
                .is_some()
            })
    }

    /// The pin a mover's pose `preview` (the tick it would run next) makes on
    /// `body`, if any. A rider is pinned when its carry would sweep into a
    /// blocker; any other body when the mover's push on it would.
    pub(super) fn pin(
        &self,
        collider: &MoverCollider,
        preview: MoverPose,
        body: &PawnBody,
    ) -> Option<PinnedBody> {
        let mover_id = collider.mover_id;
        if self.yields_as_corpse(body, mover_id) {
            return None;
        }
        if body.carry_ground == GroundRef::Mover(mover_id) {
            return self
                .blocked_carry(mover_id, preview, body.kind, body.position, &body.capsule)
                .map(|carry| PinnedBody {
                    entity: body.entity,
                    agent: body.agent,
                    direction: carry.normalize_or_zero(),
                    rider: true,
                });
        }
        let course = OneMoverPose {
            mover_id,
            pose: preview,
        };
        let push = deepest_mover_push_penetration(
            std::slice::from_ref(collider),
            &course,
            body.position,
            &body.capsule,
        )?;
        self.push_is_blocked(mover_id, body, push.normal, push.depth)
            .then_some(PinnedBody {
                entity: body.entity,
                agent: body.agent,
                direction: push.normal,
                rider: false,
            })
    }

    /// The carry `preview` gives a rider of `mover_id` standing at `position`,
    /// when that carry would sweep into a blocker; `None` when it rides on clear.
    pub(super) fn blocked_carry(
        &self,
        mover_id: u32,
        preview: MoverPose,
        kind: MovingBody,
        position: Vec3,
        capsule: &Capsule,
    ) -> Option<Vec3> {
        // The chord from `apply_mover_carry`'s start to its end stands in for
        // the tick's arc.
        let pivot = preview.transform.position - preview.tick_delta;
        let carried = pivot + preview.tick_rotation_delta * (position - pivot) + preview.tick_delta;
        let carry = carried - position;
        // One skin width short, as the push test: a contact-only sweep would
        // leave the rider touching a ceiling mover, which then reads that
        // contact as a push when it slides. A rider left under one skin of
        // headroom holds one tick short of its stop, and warns.
        self.sweep_is_blocked(mover_id, kind, position, capsule, carry, SKIN_DISTANCE)
            .then_some(carry)
    }

    /// Whether `body` already overlaps something fixed in place that stops it: a crusher's rider it
    /// keeps carrying while embedded stays pinned once the sweep starts inside.
    pub(super) fn is_embedded(&self, body: &PawnBody) -> bool {
        self.static_world.walls(body.kind).overlaps(
            body.position,
            CollisionCapsule::new(body.capsule.radius, body.capsule.half_height()),
        )
    }

    /// Whether the mover wholly contains `body`. Contact sees only triangles,
    /// so a capsule inside a hull reads clear; with no triangle crossing it,
    /// its whole axis lies on one side of the surface and its centre answers
    /// for all of it.
    pub(super) fn is_engulfed(&self, collider: &MoverCollider, body: &PawnBody) -> bool {
        let mover = std::slice::from_ref(collider);
        deepest_mover_penetration(mover, self.mover_poses, body.position, &body.capsule).is_none()
            && point_inside_mover(mover, self.mover_poses, body.position)
    }

    /// Whether a mover's push on `body` along `normal` for `depth` is blocked
    /// by static geometry or another mover. The static half mirrors the skin
    /// cast of `mover_push_is_blocked_by_walls` in `movement/mover_carry.rs`.
    pub(super) fn push_is_blocked(
        &self,
        mover_id: u32,
        body: &PawnBody,
        normal: Vec3,
        depth: f32,
    ) -> bool {
        self.sweep_is_blocked(
            mover_id,
            body.kind,
            body.position,
            &body.capsule,
            normal * depth,
            SKIN_DISTANCE,
        )
    }
}

fn direction_and_length(motion: Vec3) -> Option<(Vec3, f32)> {
    let distance = motion.length();
    (distance.is_finite() && distance > f32::EPSILON).then(|| (motion / distance, distance))
}

/// Whether any body could reach the mover within one tick of travel: a cheap
/// bound before the per-mover preview and per-body queries. The collider's
/// reach encloses every rotation about its origin.
pub(super) fn any_body_in_reach(
    collider: &MoverCollider,
    mover: &KinematicMoverComponent,
    origin: Vec3,
    tick_dt: f32,
    bodies: &[PawnBody],
) -> bool {
    let travel = if mover.speed_mps.is_finite() {
        mover.speed_mps.abs() * tick_dt.max(0.0)
    } else {
        f32::INFINITY
    };
    let reach = collider.reach() + travel + SKIN_DISTANCE;
    bodies.iter().any(|body| {
        let body_reach = body.capsule.half_height() + body.capsule.radius;
        let limit = reach + body_reach;
        let distance_squared = body.position.distance_squared(origin);
        // NaN positions fall through to the narrow phase.
        distance_squared <= limit * limit || !distance_squared.is_finite()
    })
}

/// The previewed next-tick translation of every moving mover within a tick
/// of a body: the motion a pin sweep is measured against for movers other
/// than the one pinning. `ignore_stop_hold` previews a held mover as
/// released, as the pass's own preview does.
pub(super) fn next_mover_travel(
    registry: &EntityRegistry,
    mover_colliders: &[MoverCollider],
    bodies: &[PawnBody],
    tick_dt: f32,
    ignore_stop_hold: bool,
) -> HashMap<u32, Vec3> {
    let mut travel = HashMap::new();
    if bodies.is_empty() {
        return travel;
    }
    for (entity, value) in registry.iter_with_kind(ComponentKind::KinematicMover) {
        let ComponentValue::KinematicMover(mover) = value else {
            continue;
        };
        if !mover.started || mover.completed {
            continue;
        }
        let Ok(transform) = registry.get_component::<Transform>(entity) else {
            continue;
        };
        let Some(collider) = mover_colliders
            .iter()
            .find(|collider| collider.mover_id == mover.mover_id)
        else {
            continue;
        };
        if !any_body_in_reach(collider, mover, transform.position, tick_dt, bodies) {
            continue;
        }
        let preview = super::preview_next_mover_pose(
            mover,
            *transform,
            tick_dt,
            ignore_stop_hold && mover.blocked,
        );
        travel.insert(mover.mover_id, preview.tick_delta);
    }
    travel
}

/// The pass's last step: hold any mover it left free whose next course pins
/// a body against the travel the next pre-tick test will see, with movers
/// still held parked. The pass judges each mover against the others' released
/// courses, so a mover it frees beside one that stays held would otherwise be
/// re-held next tick as a fresh onset. `no_onset` names the movers whose hold
/// here continues one already answered.
#[allow(clippy::too_many_arguments)]
pub(super) fn hold_movers_pinned_by_held_neighbours(
    registry: &mut EntityRegistry,
    static_world: &CollisionWorld,
    mover_colliders: &[MoverCollider],
    mover_poses: &dyn MoverPoseSource,
    bodies: &[PawnBody],
    corpse_yields: &[AgentMoverPair],
    blocking_state: &mut MoverBlockingState,
    tick_dt: f32,
    events: &mut Vec<(MoverEventKind, u32)>,
    no_onset: impl Fn(EntityId) -> bool,
) {
    if bodies.is_empty() {
        return;
    }
    let movers: Vec<EntityId> = registry
        .iter_with_kind(ComponentKind::KinematicMover)
        .map(|(entity, _)| entity)
        .collect();
    let mut pins = Vec::new();
    loop {
        let travel = next_mover_travel(registry, mover_colliders, bodies, tick_dt, false);
        let mut any_hold = false;
        for &entity in &movers {
            let Ok(transform) = registry.get_component::<Transform>(entity).copied() else {
                continue;
            };
            let Ok(ComponentValue::KinematicMover(mover)) =
                registry.get_component_value_mut(entity, ComponentKind::KinematicMover)
            else {
                continue;
            };
            if effective_block_policy(mover) == BlockPolicy::Crush
                || mover.blocked
                || !mover.started
                || mover.completed
            {
                continue;
            }
            let Some(collider) = mover_colliders
                .iter()
                .find(|collider| collider.mover_id == mover.mover_id)
            else {
                continue;
            };
            if !any_body_in_reach(collider, mover, transform.position, tick_dt, bodies) {
                continue;
            }
            let preview = super::preview_next_mover_pose(mover, transform, tick_dt, false);
            if !pose_has_motion(preview) {
                continue;
            }
            let world = PinWorld {
                static_world,
                mover_colliders,
                mover_poses,
                next_travel: &travel,
                corpse_yields,
            };
            pins.clear();
            pins.extend(
                bodies
                    .iter()
                    .filter_map(|body| world.pin(collider, preview, body)),
            );
            if pins.is_empty() {
                continue;
            }
            let onset = blocking_state.note_pinned(entity) && !no_onset(entity);
            apply_yield(
                mover,
                entity,
                transform.position,
                PinYield::Hold,
                onset,
                &pins,
                blocking_state,
                events,
            );
            any_hold = true;
        }
        if !any_hold {
            break;
        }
    }
}

/// What a non-crush mover does about a pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PinYield {
    Hold,
    Reverse,
}

/// Put a mover on its reversed course, as the `reverse` policy does.
pub(super) fn reverse_course(mover: &mut KinematicMoverComponent) {
    let away = -mover.direction_sign;
    super::reanchor_direction(mover, away);
    mover.target_segment = None;
    mover.started = true;
    mover.completed = false;
    mover.blocked = false;
    mover.wait_remaining_ms = 0.0;
}

/// The pose `mover` would reach on its reversed course.
fn reversed_preview(
    mover: &KinematicMoverComponent,
    transform: Transform,
    tick_dt: f32,
) -> MoverPose {
    let mut reversed = mover.clone();
    reverse_course(&mut reversed);
    super::preview_next_mover_pose(&reversed, transform, tick_dt, false)
}

/// Record the agents whose pin on a mover's reversed course turned its reversal
/// into a hold: they are what it yielded to, not the body it first touched.
pub(super) fn note_agents_pinned_by_reversal(
    world: &PinWorld<'_>,
    collider: &MoverCollider,
    mover: &KinematicMoverComponent,
    transform: Transform,
    tick_dt: f32,
    bodies: &[PawnBody],
    blocking_state: &mut MoverBlockingState,
) {
    let preview = reversed_preview(mover, transform, tick_dt);
    if !pose_has_motion(preview) {
        return;
    }
    for pin in bodies
        .iter()
        .filter(|body| body.agent)
        .filter_map(|body| world.pin(collider, preview, body))
    {
        blocking_state.note_agent_yield(pin.entity, mover.mover_id);
    }
}

/// Whether reversing `mover` gives a course that moves and pins none of
/// `bodies`. A reversal never commits a course no test previewed, and one
/// that goes nowhere (a mover still at its start) is no back-off: it holds.
pub(super) fn reversed_course_is_clear(
    world: &PinWorld<'_>,
    collider: &MoverCollider,
    mover: &KinematicMoverComponent,
    transform: Transform,
    tick_dt: f32,
    bodies: &[PawnBody],
) -> bool {
    let preview = reversed_preview(mover, transform, tick_dt);
    pose_has_motion(preview)
        && bodies
            .iter()
            .all(|body| world.pin(collider, preview, body).is_none())
}

/// Choose the yield for a pinned mover. `reverse` backs off when its heading
/// drives into every pin and the reversed course pins nothing; anything else
/// holds: a pathless mover, a pin made by spin or off the heading, or a
/// reversal onto another body.
pub(super) fn choose_yield(
    world: &PinWorld<'_>,
    collider: &MoverCollider,
    mover: &KinematicMoverComponent,
    transform: Transform,
    tick_dt: f32,
    pins: &[PinnedBody],
    bodies: &[PawnBody],
) -> PinYield {
    if effective_block_policy(mover) != BlockPolicy::Reverse {
        return PinYield::Hold;
    }
    let Some(heading) = super::blocking::mover_heading_at_tick_end(mover) else {
        return PinYield::Hold;
    };
    let drives_into_every_pin = pins.iter().all(|pin| heading.dot(pin.direction) > 0.0);
    if drives_into_every_pin
        && reversed_course_is_clear(world, collider, mover, transform, tick_dt, bodies)
    {
        PinYield::Reverse
    } else {
        PinYield::Hold
    }
}

/// Apply a yield, fire the Blocked edge on a new pin (`onset`), record each
/// pinned agent for steering, and warn once per mover per level load when the
/// pin is a rider's.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_yield(
    mover: &mut KinematicMoverComponent,
    entity: EntityId,
    position: Vec3,
    response: PinYield,
    onset: bool,
    pins: &[PinnedBody],
    blocking_state: &mut MoverBlockingState,
    events: &mut Vec<(MoverEventKind, u32)>,
) {
    match response {
        PinYield::Hold => mover.blocked = true,
        PinYield::Reverse => reverse_course(mover),
    }
    if onset {
        events.push((MoverEventKind::Blocked, mover.mover_id));
    }
    for pin in pins.iter().filter(|pin| pin.agent) {
        blocking_state.note_agent_yield(pin.entity, mover.mover_id);
    }
    if pins.iter().any(|pin| pin.rider) && blocking_state.claim_rider_yield_warning(entity) {
        let map = Vec3::new(-position.z, -position.x, position.y) / MAP_UNIT_METRES;
        log::warn!(
            "[Mover] mover {} yielded to a rider pinned on its course at TrenchBroom ({:.0}, {:.0}, {:.0}); \
             give its riders standing headroom along the path, or author `crush`",
            mover.mover_id,
            map.x,
            map.y,
            map.z,
        );
    }
}

/// Drop every corpse yield whose agent has left its mover: no overlap, no hull
/// around it, no course of the mover's about to reach it, and, for a rider, no
/// carry of the mover's still blocked. A mover held short of a yielding agent
/// touches it only by that course, and a rider a skin above its deck only by
/// that carry; dropping the yield then would hold the mover forever. `bodies`
/// is the pass's full body list; an agent missing from it has despawned or been
/// picked up.
pub(super) fn retain_corpse_yields_in_contact(
    corpse_yields: &mut Vec<AgentMoverPair>,
    registry: &EntityRegistry,
    static_world: &CollisionWorld,
    mover_colliders: &[MoverCollider],
    mover_poses: &dyn MoverPoseSource,
    bodies: &[PawnBody],
    tick_dt: f32,
) {
    // Other movers count as parked for the rider's carry here: the pass has
    // not previewed their travel yet. An empty map allocates nothing.
    let parked = HashMap::new();
    let carry_world = PinWorld {
        static_world,
        mover_colliders,
        mover_poses,
        next_travel: &parked,
        corpse_yields: &[],
    };
    corpse_yields.retain(|&(agent, mover_id)| {
        let Some(body) = bodies.iter().find(|body| body.entity == agent) else {
            return false;
        };
        let Some(collider) = mover_colliders
            .iter()
            .find(|collider| collider.mover_id == mover_id)
        else {
            return false;
        };
        let Some((entity, mover)) = registry
            .iter_with_kind(ComponentKind::KinematicMover)
            .find_map(|(entity, value)| match value {
                ComponentValue::KinematicMover(mover) if mover.mover_id == mover_id => {
                    Some((entity, mover))
                }
                _ => None,
            })
        else {
            return false;
        };
        // A crusher damages what it touches: nothing yields to one as a corpse.
        if effective_block_policy(mover) == BlockPolicy::Crush {
            return false;
        }
        let collider = std::slice::from_ref(collider);
        if deepest_mover_penetration(collider, mover_poses, body.position, &body.capsule).is_some()
            || point_inside_mover(collider, mover_poses, body.position)
        {
            return true;
        }
        if !mover.started || mover.completed {
            return false;
        }
        let Ok(transform) = registry.get_component::<Transform>(entity) else {
            return false;
        };
        let preview = super::preview_next_mover_pose(mover, *transform, tick_dt, true);
        if rides_into_a_blocker(&carry_world, collider, mover_poses, preview, body) {
            return true;
        }
        let course = OneMoverPose {
            mover_id,
            pose: preview,
        };
        deepest_mover_push_penetration(collider, &course, body.position, &body.capsule).is_some()
    });
}

/// Whether `body` rides the one mover in `collider` into a blocker: the carry
/// `preview` gives it is blocked, as `pin()` tests a rider, or the carry has
/// already pressed it into static geometry.
///
/// A rider carried into a wall is a rider still: pressed against the wall, its
/// ground can read the wall or nothing for a tick. Standing on the deck, a short
/// cast down says so.
fn rides_into_a_blocker(
    world: &PinWorld<'_>,
    collider: &[MoverCollider],
    mover_poses: &dyn MoverPoseSource,
    preview: MoverPose,
    body: &PawnBody,
) -> bool {
    let Some(mover) = collider.first() else {
        return false;
    };
    let mover_id = mover.mover_id;
    let embedded = world.is_embedded(body);
    let rides = body.carry_ground == GroundRef::Mover(mover_id)
        || mover_poses.pose(mover_id).is_some_and(|pose| {
            cast_capsule_against_movers(
                collider,
                &OneMoverPose { mover_id, pose },
                body.position,
                &body.capsule,
                Vec3::NEG_Y,
                2.0 * SKIN_DISTANCE,
                SKIN_DISTANCE,
            )
            .is_some()
        });
    rides
        && (embedded
            || world
                .blocked_carry(mover_id, preview, body.kind, body.position, &body.capsule)
                .is_some())
}

/// Re-test every started mover before the mover tick. Commands applied after
/// the blocking pass (the frame-end script drain, player-event fire lists)
/// reach the driver only along a course that pins nothing: a course into a pin
/// yields again, and a mover already held there fires no second onset.
///
/// This test only adds yields. Release stays with the pass, after movement:
/// nothing moves a pawn between ticks, so a pin the pass released stays
/// released, and a command that cleared a hold already released it.
pub fn run_mover_pin_pretest(
    registry: &mut EntityRegistry,
    static_world: &CollisionWorld,
    mover_colliders: &[MoverCollider],
    mover_poses: &dyn MoverPoseSource,
    blocking_state: &mut MoverBlockingState,
    tick_dt: f32,
    events: &mut Vec<(MoverEventKind, u32)>,
) {
    let movers: Vec<EntityId> = registry
        .iter_with_kind(ComponentKind::KinematicMover)
        .map(|(entity, _)| entity)
        .collect();
    if movers.is_empty() {
        return;
    }
    // A crusher never holds; a hold left from a policy switched to `crush`
    // after the pass releases before this tick moves it, and before its
    // travel is previewed.
    for &entity in &movers {
        if let Ok(ComponentValue::KinematicMover(mover)) =
            registry.get_component_value_mut(entity, ComponentKind::KinematicMover)
            && effective_block_policy(mover) == BlockPolicy::Crush
        {
            mover.blocked = false;
        }
    }
    let (mut bodies, corpse_yields) = blocking_state.take_pin_inputs();
    let living = collect_bodies(registry, &mut bodies);
    yield_to_pins(
        registry,
        static_world,
        mover_colliders,
        mover_poses,
        &bodies[..living],
        &corpse_yields,
        &movers,
        blocking_state,
        tick_dt,
        events,
    );
    blocking_state.restore_pin_inputs(bodies, corpse_yields);
}

/// The pre-tick test proper: yield every started mover whose course pins one of
/// `bodies`.
#[allow(clippy::too_many_arguments)]
fn yield_to_pins(
    registry: &mut EntityRegistry,
    static_world: &CollisionWorld,
    mover_colliders: &[MoverCollider],
    mover_poses: &dyn MoverPoseSource,
    bodies: &[PawnBody],
    corpse_yields: &[AgentMoverPair],
    movers: &[EntityId],
    blocking_state: &mut MoverBlockingState,
    tick_dt: f32,
    events: &mut Vec<(MoverEventKind, u32)>,
) {
    if bodies.is_empty() {
        return;
    }
    let mut travel = next_mover_travel(registry, mover_colliders, bodies, tick_dt, false);
    let mut held = HashSet::new();
    let mut reversed = HashSet::new();
    let mut pins = Vec::new();
    // A yield changes that mover's travel, which can pin a body another
    // mover's course had cleared, a reversed course included: repeat until
    // no mover newly yields. A mover reverses at most once here; pinned again,
    // it holds.
    loop {
        let mut any_yield = false;
        for &entity in movers {
            if held.contains(&entity) {
                continue;
            }
            let Ok(transform) = registry.get_component::<Transform>(entity).copied() else {
                continue;
            };
            let Ok(ComponentValue::KinematicMover(mover)) =
                registry.get_component_value_mut(entity, ComponentKind::KinematicMover)
            else {
                continue;
            };
            if effective_block_policy(mover) == BlockPolicy::Crush
                || !mover.started
                || mover.completed
            {
                continue;
            }
            let Some(collider) = mover_colliders
                .iter()
                .find(|collider| collider.mover_id == mover.mover_id)
            else {
                continue;
            };
            if !any_body_in_reach(collider, mover, transform.position, tick_dt, bodies) {
                continue;
            }
            let preview = super::preview_next_mover_pose(mover, transform, tick_dt, true);
            if !pose_has_motion(preview) {
                continue;
            }
            let world = PinWorld {
                static_world,
                mover_colliders,
                mover_poses,
                next_travel: &travel,
                corpse_yields,
            };
            pins.clear();
            pins.extend(
                bodies
                    .iter()
                    .filter_map(|body| world.pin(collider, preview, body)),
            );
            if pins.is_empty() {
                continue;
            }
            let response = if reversed.contains(&entity) {
                PinYield::Hold
            } else {
                choose_yield(&world, collider, mover, transform, tick_dt, &pins, bodies)
            };
            // A mover already held, or already yielded here, has not been
            // released: no new onset.
            let onset = blocking_state.note_pinned(entity) && !mover.blocked;
            apply_yield(
                mover,
                entity,
                transform.position,
                response,
                onset,
                &pins,
                blocking_state,
                events,
            );
            let next = match response {
                PinYield::Hold => {
                    held.insert(entity);
                    Vec3::ZERO
                }
                PinYield::Reverse => {
                    reversed.insert(entity);
                    super::preview_next_mover_pose(mover, transform, tick_dt, false).tick_delta
                }
            };
            travel.insert(mover.mover_id, next);
            any_yield = true;
        }
        if !any_yield {
            break;
        }
    }
}
