// Movable navigation agent: collide-and-slide controller.
//
// A minimal capsule sweep-and-slide for navmesh agents: mover carry and
// displacement, iterative slide, step-up, ground-stick, gravity and mover
// release. It shares geometry with the player substrate (`movement::swept`,
// `movement::mover_carry`), passing its own step tuning, but keeps its own
// controller: the player's `integrate_collision` is player-coupled. The agent is
// a custom-kinematic capsule, not a simulated rigid body: collision queries only.
//
// See: context/lib/movement.md §1 (custom-kinematic capsule, collision-only), §6
//      context/lib/entity_model.md §7 (collision)

use glam::Vec3;
use parry3d::shape::Capsule;

mod climb;
mod spacing;
pub use climb::{AgentClimb, HeldSteering, steering_held_on_slope};
pub use spacing::space_from_players;

use crate::collision::moving::{
    CollisionSource, CombinedCollisionWorld, MoverPose, MoverPoseSource, MoverTranslationLeg,
    point_inside_mover,
};
use crate::collision::{CollisionCapsule, SKIN_DISTANCE, StaticOverlap};
use crate::movement::mover_carry::{
    apply_mover_carry, displace_from_movers, displace_out_of_hull, embedded_in_mover,
    ground_ref_from_hit, mover_release_velocity,
};
use crate::movement::overlap_check::check_own_movement;
use crate::movement::shove_ledge::{Swept, sweep_held_at_ledge};
use crate::movement::surface_follow;
use crate::movement::swept::{
    StepParams, floor_below, ground_stick_reach, resting_floor, snap_to_floor, step_up,
};
use postretro_collision::{EnvironmentView, resolve_gravity};
use postretro_entities::components::agent::AgentComponent;
use postretro_foundation::GroundRef;

/// Iteration cap for the slide loop — bounds work when a capsule wedges into a
/// corner. Matches the player substrate's budget; four projections resolve any
/// realistic concave-wall contact within one tick.
const SLIDE_ITERATIONS: u32 = 4;

/// Vertical lift margin added on top of `step_height` when the step-up probe
/// commits, so the engine-owned collision capsule clears the step's top edge
/// without an immediate skin-contact hit. Must exceed `SKIN_DISTANCE`.
const STEP_UP_LIFT_MARGIN: f32 = 0.05;
const _: () = assert!(STEP_UP_LIFT_MARGIN > SKIN_DISTANCE);

/// Separation nudge applied along the contact normal on a TOI=0 (resting)
/// contact, to break out of the skin band so the next sweep iteration makes
/// tangential progress. Consumes zero `dt` (not a physics step).
///
/// Must stay below `crate::collision::OVERLAP_TOLERANCE` (0.5 mm): the tick
/// overlap invariant exempts the nudge for that reason.
const NORMAL_NUDGE: f32 = 1.0e-4;

/// Termination guard: when remaining motion length squared falls below this,
/// the slide loop exits rather than spinning on sub-millimetre advances.
const SLIDE_REMAINING_EPSILON_SQ: f32 = 1.0e-10;

/// Capsule geometry the controller sweeps with. `step_height` is carried IN (not
/// hardcoded) so the step-up / ground-stick logic uses the baked step the
/// agent was seeded with — downstream steering builds this from the agent
/// component's stored `radius` / `height` / `step_height`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AgentCapsule {
    pub radius: f32,
    /// Distance from the capsule center to one cylinder endpoint, EXCLUDING the
    /// hemispherical end cap. From the agent component: `height / 2.0 - radius`.
    pub half_height: f32,
    /// Maximum vertical step the agent climbs in one tick.
    pub step_height: f32,
    /// A surface is floor to this agent when its contact normal's Y component
    /// is at least this (`SlopeParams::cos_footing`).
    pub cos_footing: f32,
}

/// What moves an agent horizontally over one step, m/s. Any Y is ignored.
#[derive(Debug, Clone, Copy, Default)]
pub struct AgentMotion<'a> {
    /// The agent's own drive, before the slope takes its share.
    pub steering: Vec3,
    /// Knockback's travel, and any other velocity no slope slows.
    pub thrown: Vec3,
    /// Moves the agent with the rest of the step but leaves no momentum: the
    /// returned velocity excludes it ([`space_from_players`]). Each part holds
    /// it at a ledge the agent stands above.
    pub shove: Vec3,
    /// `None` for a body no slope slows.
    pub climb: Option<AgentClimb<'a>>,
}

impl AgentMotion<'_> {
    /// Steering alone, on a body no slope slows.
    pub fn steered(steering: Vec3) -> Self {
        Self {
            steering,
            ..Self::default()
        }
    }
}

impl AgentCapsule {
    /// Build the collision capsule. The capsule's `+Y` axis maps directly to world
    /// `+Y`, matching the `cast_capsule` / player-capsule convention; endpoints
    /// sit at `center ± half_height * Y`, the end-cap spheres extend `radius`
    /// beyond.
    fn collision_shape(&self) -> CollisionCapsule {
        CollisionCapsule::new(self.radius, self.half_height)
    }

    /// The capsule steering moves a living agent with.
    pub fn of(agent: &AgentComponent) -> Self {
        Self {
            radius: agent.radius,
            half_height: agent.half_height(),
            step_height: agent.step_height,
            cos_footing: agent.slopes.cos_footing(),
        }
    }

    /// The agent's step tuning for the shared step-up and snap-to-floor
    /// primitives: its baked step height, its own lift margin and its footing.
    fn step_params(&self) -> StepParams {
        StepParams {
            step_height: self.step_height,
            lift_margin: STEP_UP_LIFT_MARGIN,
            cos_walkable: self.cos_footing,
        }
    }
}

/// Result of one collide-and-slide step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlideResult {
    /// Resolved capsule-center position after the slide + gravity + ground-stick.
    pub position: Vec3,
    /// What the agent rests on after this step: the walkable floor it reached or
    /// re-acquired, or `Airborne`.
    pub ground: GroundRef,
    /// Live velocity after the step (horizontal projected by wall contacts,
    /// vertical carrying gravity / ground state). The caller stores this back on
    /// the agent so momentum and fall speed persist across ticks.
    pub velocity: Vec3,
    /// The step ended inside static geometry after starting clear; the caller
    /// logs it (`movement_overlap`).
    pub overlap: Option<StaticOverlap>,
    /// The mover whose wall-like face first stopped the step, when that mover
    /// moved or turned this tick. Steering decides whether it will clear the
    /// way by itself (a door that rests at its stops) and the stall is a wait.
    pub walled_by_moving_mover: Option<u32>,
    /// The horizontal velocity the slope took from the agent's steering, the
    /// mean over the step. Steering expects that much less progress.
    pub lost_to_slope: Vec3,
    /// The step's last part began on a face the agent gains nothing up.
    pub on_unclimbable: bool,
}

/// Resolve one tick of agent motion: take what moves it horizontally, the
/// current capsule-center position, the ground it stood on, the carried vertical
/// velocity, and dt. In the player substrate's order: mover carry, mover
/// displacement, combined sweep (gravity, step-up, slide, ground-stick), ground
/// reference, mover release. Returns the resolved position, the ground and the
/// post-step velocity.
///
/// Release velocity lands in `knockback_velocity` and in the returned velocity,
/// whose total includes knockback, so it survives steering's horizontal
/// replacement and decays with knockback drag.
///
/// The vertical channel is owned by the controller: `vertical_velocity` carries the
/// fall speed in from the previous tick (0 when freshly grounded). Gravity is
/// resolved from `environment` once, at the tick-start `position`
/// ([`agent_gravity`]).
#[allow(clippy::too_many_arguments)]
pub fn collide_and_slide(
    collision: &CombinedCollisionWorld<'_>,
    capsule: &AgentCapsule,
    position: Vec3,
    previous_ground: GroundRef,
    motion: &AgentMotion<'_>,
    vertical_velocity: f32,
    knockback_velocity: &mut Vec3,
    environment: EnvironmentView<'_>,
    dt: f32,
) -> SlideResult {
    collide_and_slide_in_parts(
        collision,
        capsule,
        position,
        previous_ground,
        motion,
        vertical_velocity,
        knockback_velocity,
        environment,
        dt,
        1,
    )
}

/// [`collide_and_slide`] for a step spanning several ticks, swept as
/// `substeps` equal parts. The swept primitives meet one step-up and one floor
/// snap per sweep, so a long step through stairs or over a crest is split
/// where a single sweep would stall or float. The tick's mover carry and push
/// land once, in the first part; the rest sweep against movers at rest in
/// their tick-end poses. Release velocity is judged once, across the whole
/// step. One part is [`collide_and_slide`] exactly.
#[allow(clippy::too_many_arguments)]
pub fn collide_and_slide_in_parts(
    collision: &CombinedCollisionWorld<'_>,
    capsule: &AgentCapsule,
    position: Vec3,
    previous_ground: GroundRef,
    motion: &AgentMotion<'_>,
    vertical_velocity: f32,
    knockback_velocity: &mut Vec3,
    environment: EnvironmentView<'_>,
    dt: f32,
    substeps: u32,
) -> SlideResult {
    let substeps = substeps.max(1);
    let part_dt = dt / substeps as f32;
    let mut result = slide_held_at_ledge(
        collision,
        capsule,
        position,
        previous_ground,
        motion,
        vertical_velocity,
        knockback_velocity,
        environment,
        part_dt,
    );
    let at_rest = PosesAtRest {
        poses: collision.poses,
    };
    let resting = CombinedCollisionWorld::new(
        collision.static_world,
        collision.movers,
        &at_rest,
        collision.body,
    );
    for _ in 1..substeps {
        let part = slide_held_at_ledge(
            &resting,
            capsule,
            result.position,
            result.ground,
            motion,
            result.velocity.y,
            knockback_velocity,
            environment,
            part_dt,
        );
        result = SlideResult {
            overlap: result.overlap.or(part.overlap),
            walled_by_moving_mover: result
                .walled_by_moving_mover
                .or(part.walled_by_moving_mover),
            lost_to_slope: result.lost_to_slope + part.lost_to_slope,
            ..part
        };
    }
    result.lost_to_slope /= substeps as f32;
    if let Some(release) =
        mover_release_velocity(previous_ground, result.ground, collision, result.position)
    {
        result.velocity += release;
        *knockback_velocity += release;
    }
    result
}

/// Movers in their tick-end poses with this tick's motion spent: a later part
/// of a split step neither rides nor is pushed by a mover a second time.
struct PosesAtRest<'a> {
    poses: &'a dyn MoverPoseSource,
}

impl MoverPoseSource for PosesAtRest<'_> {
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        self.poses.pose(mover_id).map(|pose| MoverPose {
            tick_delta: Vec3::ZERO,
            tick_rotation_delta: glam::Quat::IDENTITY,
            ..pose
        })
    }
}

/// [`collide_and_slide_in_parts`] for a body walking out of `mover_id`'s course. A body
/// embedded in that mover walks as if it were not there: every sweep from inside
/// it stops at once, so the walk would never start. A body merely touching it, or
/// riding it, keeps it solid and keeps its floor.
#[allow(clippy::too_many_arguments)]
pub fn escape_slide(
    collision: &CombinedCollisionWorld<'_>,
    capsule: &AgentCapsule,
    position: Vec3,
    previous_ground: GroundRef,
    mover_id: u32,
    motion: &AgentMotion<'_>,
    vertical_velocity: f32,
    knockback_velocity: &mut Vec3,
    environment: EnvironmentView<'_>,
    dt: f32,
    substeps: u32,
) -> SlideResult {
    let embedded = previous_ground != GroundRef::Mover(mover_id)
        && embedded_in_mover(
            collision,
            mover_id,
            &capsule.collision_shape().parry(),
            position,
        );
    if !embedded {
        return collide_and_slide_in_parts(
            collision,
            capsule,
            position,
            previous_ground,
            motion,
            vertical_velocity,
            knockback_velocity,
            environment,
            dt,
            substeps,
        );
    }
    let poses = PosesWithout {
        poses: collision.poses,
        mover_id,
    };
    collide_and_slide_in_parts(
        &CombinedCollisionWorld::new(
            collision.static_world,
            collision.movers,
            &poses,
            collision.body,
        ),
        capsule,
        position,
        previous_ground,
        motion,
        vertical_velocity,
        knockback_velocity,
        environment,
        dt,
        substeps,
    )
}

/// A pose source with one mover missing: queries skip a mover with no pose.
struct PosesWithout<'a> {
    poses: &'a dyn MoverPoseSource,
    mover_id: u32,
}

impl MoverPoseSource for PosesWithout<'_> {
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        (mover_id != self.mover_id)
            .then(|| self.poses.pose(mover_id))
            .flatten()
    }

    fn translation_legs(&self, mover_id: u32) -> Option<&[MoverTranslationLeg]> {
        self.poses.translation_legs(mover_id)
    }

    fn had_endpoint_arrival(&self, mover_id: u32) -> bool {
        self.poses.had_endpoint_arrival(mover_id)
    }
}

/// One tick of corpse motion: gravity, mover carry and displacement, and no
/// steering, knockback or release velocity. A corpse keeps the place it fell, so
/// a killing blow or a lift it slides off starts no slide.
pub fn settle_corpse(
    collision: &CombinedCollisionWorld<'_>,
    capsule: &AgentCapsule,
    position: Vec3,
    previous_ground: GroundRef,
    vertical_velocity: f32,
    environment: EnvironmentView<'_>,
    dt: f32,
) -> SlideResult {
    let mut knockback = Vec3::ZERO;
    slide(
        collision,
        capsule,
        position,
        previous_ground,
        &AgentMotion::default(),
        vertical_velocity,
        &mut knockback,
        environment,
        dt,
    )
    .outcome
}

/// Mover carry and displacement alone, for a body whose own step does not run
/// this tick: a scheduled agent between its steps rides its lift and is pushed
/// by doors every tick, and moves itself only on its step, whose
/// [`collide_and_slide`] carries it for that tick once. Its ground, velocity
/// and release wait for that step, so a mover that leaves it between steps
/// releases it there.
///
/// A body this tick's carry would leave on no walkable mover face (a trapdoor
/// or drawbridge tilting past the walkable slope) is not carried, only
/// displaced: a 60 Hz rider's own sweep finds no ground there and stops riding.
pub fn carry_without_step(
    collision: &CombinedCollisionWorld<'_>,
    capsule: &AgentCapsule,
    position: Vec3,
    previous_ground: GroundRef,
) -> Vec3 {
    let ground = if still_held_by_mover(collision, capsule, position, previous_ground) {
        previous_ground
    } else {
        GroundRef::Airborne
    };
    carry_and_displace(
        collision,
        &capsule.collision_shape().parry(),
        position,
        ground,
    )
}

/// Whether a mover still holds the body on a walkable face once this tick's
/// carry moves it: its carried pose rests on a mover, classified as the 60 Hz
/// ground-stick classifies it ([`resting_floor`]), so a body perched on the
/// deck's rim is held and one across the seam of two movers moving together is
/// held by either. No floor in reach, or none walkable, holds it. Any other
/// ground, and a mover that did not move this tick, need no probe.
fn still_held_by_mover(
    collision: &CombinedCollisionWorld<'_>,
    capsule: &AgentCapsule,
    position: Vec3,
    previous_ground: GroundRef,
) -> bool {
    if !matches!(previous_ground, GroundRef::Mover(_)) {
        return true;
    }
    let carried = apply_mover_carry(position, previous_ground, collision);
    if carried == position {
        return true;
    }
    resting_floor(
        collision,
        capsule.collision_shape(),
        carried,
        ground_stick_reach(capsule.step_params()),
        capsule.cos_footing,
    )
    .is_some_and(|floor| matches!(floor.ground, GroundRef::Mover(_)))
}

/// The tick's mover carry, then displacement out of any mover it left the body
/// in: the movement.md §6 order, before the body's own sweep.
fn carry_and_displace(
    collision: &CombinedCollisionWorld<'_>,
    parry_shape: &Capsule,
    position: Vec3,
    previous_ground: GroundRef,
) -> Vec3 {
    let current_pos = apply_mover_carry(position, previous_ground, collision);
    displace_out_of_hull(previous_ground, collision, parry_shape, current_pos).unwrap_or_else(
        || displace_from_movers(previous_ground, collision, parry_shape, current_pos),
    )
}

/// [`slide`] with as much of `shove` as leaves a grounded agent on its floor.
#[allow(clippy::too_many_arguments)]
fn slide_held_at_ledge(
    collision: &CombinedCollisionWorld<'_>,
    capsule: &AgentCapsule,
    position: Vec3,
    previous_ground: GroundRef,
    motion: &AgentMotion<'_>,
    vertical_velocity: f32,
    knockback_velocity: &mut Vec3,
    environment: EnvironmentView<'_>,
    dt: f32,
) -> SlideResult {
    let start = *knockback_velocity;
    let mut sweep = |shove: Vec3| {
        *knockback_velocity = start;
        slide(
            collision,
            capsule,
            position,
            previous_ground,
            &AgentMotion { shove, ..*motion },
            vertical_velocity,
            knockback_velocity,
            environment,
            dt,
        )
    };
    let shove = motion.shove;
    if shove == Vec3::ZERO || !previous_ground.is_grounded() {
        return sweep(shove).outcome;
    }
    sweep_held_at_ledge(
        collision,
        capsule.collision_shape(),
        capsule.step_params(),
        motion.steering + motion.thrown,
        shove,
        dt,
        sweep,
    )
}

/// Everything in [`collide_and_slide`] short of release velocity.
#[allow(clippy::too_many_arguments)]
fn slide(
    collision: &CombinedCollisionWorld<'_>,
    capsule: &AgentCapsule,
    position: Vec3,
    previous_ground: GroundRef,
    motion: &AgentMotion<'_>,
    vertical_velocity: f32,
    knockback_velocity: &mut Vec3,
    environment: EnvironmentView<'_>,
    dt: f32,
) -> Swept<SlideResult> {
    let collision_shape = capsule.collision_shape();
    let parry_shape = collision_shape.parry();
    let step = capsule.step_params();
    let gravity = agent_gravity(environment, position);

    let mut current_pos = carry_and_displace(collision, &parry_shape, position, previous_ground);
    // Mover policy polices carry and displacement; the tick overlap check covers
    // the agent's own movement from here.
    let checked_start = current_pos;
    let mut remaining_dt = dt;
    let mut ground = GroundRef::Airborne;
    let mut walled_by_moving_mover = None;
    let mut met_wall = false;
    let mut steep_face = None;

    // Motion keeps to the floor it meets, landing included. A body thrown
    // upward leaves the floor it stood on.
    let face = (vertical_velocity <= 0.0 && previous_ground.is_grounded())
        .then(|| {
            surface_follow::carrying_slope(
                collision,
                collision_shape,
                current_pos,
                capsule.cos_footing,
            )
        })
        .flatten();

    // Compose the tick velocity: what the slope leaves of the steering, what
    // throws and shoves the body, and integrated gravity.
    let horizontal = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
    let wanted = horizontal(motion.steering);
    let HeldSteering {
        mut steering,
        mut on_unclimbable,
        mut grade,
    } = match (face, motion.climb) {
        (Some(face), Some(climb)) => climb.hold(collision, face, capsule.step_height, wanted),
        _ => HeldSteering::free(wanted),
    };
    let mut lost_to_slope = wanted - steering;
    // The slope that has had its share of the steering.
    let mut graded = face.map(|face| face.normal);
    let mut shove = motion.shove;
    let mut velocity = steering
        + horizontal(motion.thrown)
        + horizontal(shove)
        + Vec3::Y * (vertical_velocity + gravity * dt);

    // Step-up probe before the slide loop: lift only commits when a wall-like
    // obstacle blocks horizontal motion AND a walkable surface sits within the
    // step beneath the lifted position. Pure walls skip the lift.
    let horiz = horizontal(velocity);
    // The face the body is following, from the start pose until the sweep meets
    // another floor.
    let mut followed = face.map(|face| face.normal);
    let mut falling = velocity.y;
    if velocity.y <= 0.0
        && let Some(lifted) = step_up(
            collision,
            collision_shape,
            current_pos,
            horiz,
            remaining_dt,
            step,
        )
    {
        current_pos = lifted;
        followed = None;
    }
    if let Some(face) = followed {
        velocity = surface_follow::along(velocity, face);
    }

    // Iterative project-and-advance slide.
    for _ in 0..SLIDE_ITERATIONS {
        let speed = velocity.length();
        if speed < 1e-6 || remaining_dt <= 0.0 {
            break;
        }
        let dir = velocity / speed;
        let max_toi = speed * remaining_dt;
        if max_toi * max_toi < SLIDE_REMAINING_EPSILON_SQ {
            break;
        }
        let hit = collision.cast_capsule(current_pos, &parry_shape, dir, max_toi);
        match hit {
            None => {
                current_pos += velocity * remaining_dt;
                break;
            }
            Some(h) => {
                let toi = h.time_of_impact.max(0.0);
                let normal = h.normal;
                let consumed = if speed > 0.0 {
                    toi / speed
                } else {
                    remaining_dt
                };

                let is_floor = surface_follow::meets_floor(
                    collision,
                    collision_shape,
                    current_pos + dir * toi,
                    normal,
                    capsule.cos_footing,
                    followed.is_none() && velocity.y > 0.0,
                );
                if is_floor {
                    ground = ground_ref_from_hit(h);
                } else if !met_wall {
                    // Only the first wall met: a later one is brushed in the
                    // slide, not what stopped the agent. Floors come first,
                    // since gravity aims every grounded step down.
                    met_wall = true;
                    if let CollisionSource::Mover(mover_id) = h.source
                        && mover_in_motion(collision, mover_id)
                    {
                        walled_by_moving_mover = Some(mover_id);
                    }
                }
                current_pos += dir * toi;
                if is_floor {
                    // The body turns onto the new floor, and no layer loses
                    // horizontal speed to it.
                    velocity.y = 0.0;
                    falling = 0.0;
                    knockback_velocity.y = 0.0;
                    shove.y = 0.0;
                    followed = surface_follow::is_sloped(normal).then_some(normal);
                    // A slope met on the way takes its share from here on, or a
                    // long step would run up a face the body cannot climb.
                    if let Some(climb) = motion.climb
                        && followed.is_some()
                        && !graded.is_some_and(|face| surface_follow::is_same_face(face, normal))
                        && let Some(met) = surface_follow::touched_face(
                            collision,
                            collision_shape,
                            current_pos,
                            normal,
                        )
                    {
                        graded = Some(met.normal);
                        let held = climb.hold(collision, met, capsule.step_height, steering);
                        lost_to_slope += steering - held.steering;
                        velocity += held.steering - steering;
                        steering = held.steering;
                        on_unclimbable = held.on_unclimbable;
                        grade = held.grade;
                    }
                } else {
                    followed = surface_follow::after_contact(
                        collision,
                        collision_shape,
                        current_pos,
                        followed,
                        normal,
                    );
                    let turned = |v: Vec3| surface_follow::turned_by_contact(v, followed, normal);
                    let before = steering;
                    if normal.y > 0.0 {
                        let off = climb::off_steep_face(steering, normal);
                        velocity += off - steering;
                        steering = off;
                        steep_face = Some(normal);
                    } else {
                        steering = turned(steering);
                    }
                    velocity = turned(velocity);
                    *knockback_velocity = turned(*knockback_velocity);
                    shove = turned(shove);
                    // The slope takes its share of the climb a wall turns
                    // steering into.
                    if followed.is_some()
                        && let Some(grade) = grade
                    {
                        let held = grade
                            .wall_climb(horizontal(before).length())
                            .held(before, horizontal(steering));
                        let lost = horizontal(steering) - held;
                        lost_to_slope += lost;
                        velocity -= lost;
                        steering -= lost;
                    }
                }
                if let Some(face) = followed {
                    velocity = surface_follow::along(velocity, face);
                }

                if toi <= 1e-6 {
                    // Resting contact: nudge off the surface (zero-dt) so the
                    // next iteration's sweep makes tangential progress, rather
                    // than re-reporting TOI=0 in place. Off a slope the body
                    // stands on it goes straight up: along the normal, a body
                    // at rest would creep downhill a nudge a tick.
                    let off = if is_floor { Vec3::Y } else { normal };
                    // Under a ceiling a body on a slope has no room for it.
                    if followed.is_none() || !surface_follow::is_overhead(off) {
                        current_pos += off * NORMAL_NUDGE;
                    }
                } else {
                    remaining_dt = (remaining_dt - consumed).max(0.0);
                }
            }
        }
    }

    // Following is this step's path, never momentum: a crest launches nobody,
    // and running off a downhill edge falls as from level ground.
    if followed.is_some() {
        velocity.y = falling.min(0.0);
    }

    let climbed = current_pos.y - checked_start.y;
    // Ground-stick: snap the capsule down onto a walkable floor within the step
    // envelope so it does not float a tick after cresting a step or sliding off
    // a wall corner. Only when not climbing (vertical velocity non-positive).
    if velocity.y <= 1e-3
        && let Some((snapped, floor)) =
            snap_to_floor(collision, collision_shape, current_pos, step, climbed)
    {
        current_pos = snapped;
        ground = floor.ground;
    }

    ground = ground_outside_mover_hull(
        collision,
        collision_shape,
        current_pos,
        previous_ground,
        ground,
        step,
    );

    velocity -= shove;
    if let Some(normal) = steep_face {
        climb::shed_lost_climb(knockback_velocity, velocity - steering, normal);
    }

    // Once resting on the floor, stop accumulating downward speed so the next
    // tick's gravity integration starts from rest (no runaway fall while
    // grounded). Wall-projected residual +Y is also cleared when grounded.
    if ground.is_grounded() {
        velocity.y = 0.0;
        knockback_velocity.y = 0.0;
    }

    // A body carried past the face's top or foot stands on it no more, and routes
    // must not start from there.
    let on_unclimbable = on_unclimbable
        && !(ground.is_grounded()
            && surface_follow::carrying_slope(
                collision,
                collision_shape,
                current_pos,
                capsule.cos_footing,
            )
            .is_none());

    let outcome = SlideResult {
        position: current_pos,
        ground,
        velocity,
        overlap: check_own_movement(collision, checked_start, current_pos, collision_shape),
        walled_by_moving_mover,
        lost_to_slope,
        on_unclimbable,
    };
    Swept {
        from: checked_start,
        to: current_pos,
        outcome,
    }
}

/// A body wholly inside a mover touches only the far side of its hull, which is
/// no floor: standing on it would carry the body along, where an engulfed body
/// stays put until the mover moves off it. Checked as ground changes, so a rider
/// pays nothing.
fn ground_outside_mover_hull(
    collision: &CombinedCollisionWorld<'_>,
    shape: CollisionCapsule,
    position: Vec3,
    previous_ground: GroundRef,
    ground: GroundRef,
    step: StepParams,
) -> GroundRef {
    let GroundRef::Mover(mover_id) = ground else {
        return ground;
    };
    if previous_ground == ground {
        return ground;
    }
    let Some(mover) = collision
        .movers
        .iter()
        .find(|mover| mover.mover_id == mover_id)
    else {
        return ground;
    };
    if !point_inside_mover(std::slice::from_ref(mover), collision.poses, position) {
        return ground;
    }
    let static_only = CombinedCollisionWorld::static_only(collision.static_world, collision.body);
    floor_below(
        &static_only,
        shape,
        position,
        ground_stick_reach(step),
        step.cos_walkable,
    )
    .map_or(GroundRef::Airborne, |floor| floor.ground)
}

/// Whether `ground` is a mover that moved this tick. A carried body's world
/// displacement is the mover's as well as its own, so it says nothing about
/// whether the body is stuck.
pub fn carried_by_mover(collision: &CombinedCollisionWorld<'_>, ground: GroundRef) -> bool {
    let GroundRef::Mover(mover_id) = ground else {
        return false;
    };
    mover_in_motion(collision, mover_id)
}

/// Whether `mover_id` moved or turned this tick.
fn mover_in_motion(collision: &CombinedCollisionWorld<'_>, mover_id: u32) -> bool {
    collision.poses.pose(mover_id).is_some_and(|pose| {
        pose.tick_delta != Vec3::ZERO || pose.tick_rotation_delta != glam::Quat::IDENTITY
    })
}

/// The gravity an agent integrates this tick: the environment's gravity at the
/// agent's own tick-start position, downward part only. The slide below adds it
/// every tick, grounded included, with no clamp, so upward gravity would lift the
/// agent off the navmesh; in an upward-gravity volume the agent behaves as in zero
/// gravity. Agents resolve gravity alone: they ignore push and never swim, so
/// they skip the fluid's capsule-segment query.
fn agent_gravity(environment: EnvironmentView<'_>, position: Vec3) -> f32 {
    resolve_gravity(environment, position).min(0.0)
}

#[cfg(test)]
mod blocking_volume_tests;
#[cfg(test)]
mod overlap_tests;

#[cfg(test)]
mod slope_edge_tests;
#[cfg(test)]
mod step_from_slope_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::{COS_WALKABLE, CollisionWorld, MovingBody};
    use glam::Vec3;

    /// Agent capsule fixture: 0.35 m radius, 1.8 m total height, 0.4 m step.
    /// half_height = 1.8/2 - 0.35 = 0.55.
    fn agent_capsule() -> AgentCapsule {
        AgentCapsule {
            radius: 0.35,
            half_height: 0.55,
            step_height: 0.4,
            cos_footing: COS_WALKABLE,
        }
    }

    /// A large floor at y=0 plus a vertical wall at x=2 (facing -X), built as a
    /// single trimesh so an agent driven toward +X must slide along the wall
    /// rather than pass through it.
    ///
    /// Floor: XZ square [-50, 50]. Wall: a tall quad in the YZ plane at x=2,
    /// spanning z in [-50, 50], y in [0, 4]. The wall is long in Z so an agent
    /// steered diagonally slides along it for the whole test rather than running
    /// off its end.
    fn floor_and_wall_world() -> CollisionWorld {
        let mut points: Vec<Vec3> = Vec::new();
        let mut tris: Vec<[u32; 3]> = Vec::new();

        // Floor quad.
        let base = points.len() as u32;
        points.push(Vec3::new(-50.0, 0.0, -50.0));
        points.push(Vec3::new(50.0, 0.0, -50.0));
        points.push(Vec3::new(50.0, 0.0, 50.0));
        points.push(Vec3::new(-50.0, 0.0, 50.0));
        tris.push([base, base + 1, base + 2]);
        tris.push([base, base + 2, base + 3]);

        // Wall quad at x=2 (two-sided not needed: agent approaches from -X).
        let base = points.len() as u32;
        points.push(Vec3::new(2.0, 0.0, -50.0));
        points.push(Vec3::new(2.0, 4.0, -50.0));
        points.push(Vec3::new(2.0, 4.0, 50.0));
        points.push(Vec3::new(2.0, 0.0, 50.0));
        tris.push([base, base + 1, base + 2]);
        tris.push([base, base + 2, base + 3]);

        CollisionWorld::from_triangles_for_test(points, tris)
    }

    /// Resting height of a grounded capsule: its center sits
    /// `half_height + radius + SKIN_DISTANCE` above the floor contact (the
    /// sweep never touches geometry — it rests one skin width away).
    fn rest_height(capsule: &AgentCapsule) -> f32 {
        capsule.half_height + capsule.radius + SKIN_DISTANCE
    }

    #[test]
    fn agent_capsule_builds_engine_owned_collision_shape() {
        let capsule = agent_capsule();
        let shape = capsule.collision_shape();
        assert!((shape.radius - 0.35).abs() < 1e-6);
        assert!((shape.half_height - 0.55).abs() < 1e-6);
    }

    #[test]
    fn agent_steered_into_wall_slides_and_stays_outside_collider() {
        // Drive the agent straight at the +X wall (and along +Z) over many
        // fixed ticks. It must slide along the wall, never penetrating x=2, and
        // make progress in +Z (the unobstructed tangent).
        let world = floor_and_wall_world();
        let capsule = agent_capsule();
        let dt = 1.0 / 60.0;
        let gravity = -20.0;

        // Start grounded at rest height, away from the wall.
        let mut pos = Vec3::new(0.0, rest_height(&capsule), 0.0);
        let mut vertical = 0.0;
        // Desired velocity points into the wall (+X) and along it (+Z).
        let desired = Vec3::new(4.0, 0.0, 3.0);

        // The capsule SURFACE (center + radius) must never cross the wall plane
        // at x=2 — that is "never ends inside the collider". The capsule rests
        // one SKIN_DISTANCE shy of the wall, but the resting-contact NORMAL_NUDGE
        // can let the center sit a hair inside the nominal skin band; the hard
        // invariant is the surface, not the full skin clearance. A tiny epsilon
        // absorbs float round-off at the contact.
        const PENETRATION_EPSILON: f32 = 1e-3;
        let wall_x = 2.0;

        let mut advanced_z = false;
        for _ in 0..240 {
            let mut knockback = Vec3::ZERO;
            let result = collide_and_slide(
                &CombinedCollisionWorld::static_only(&world, MovingBody::Npc),
                &capsule,
                pos,
                GroundRef::World,
                &AgentMotion::steered(desired),
                vertical,
                &mut knockback,
                postretro_collision::EnvironmentView::level_only(gravity),
                dt,
            );
            pos = result.position;
            vertical = result.velocity.y;

            assert!(
                pos.x + capsule.radius <= wall_x + PENETRATION_EPSILON,
                "capsule surface penetrated the wall: center x={} + radius {} crossed x={}",
                pos.x,
                capsule.radius,
                wall_x
            );
            if pos.z > 0.5 {
                advanced_z = true;
            }
        }

        assert!(
            advanced_z,
            "agent should slide along the wall and advance in +Z, ended at {pos:?}"
        );
        // It should have pressed up against the wall (within a capsule radius of
        // the resting clearance), proving it actually reached and slid the wall
        // rather than stopping short.
        assert!(
            pos.x > 2.0 - capsule.radius - SKIN_DISTANCE - 0.1,
            "agent should rest against the wall, x={}",
            pos.x
        );
    }

    #[test]
    fn grounded_agent_rests_one_skin_above_floor_contact() {
        // An agent with no horizontal intent, dropped slightly above the floor,
        // settles to the ground-stick rest height (one SKIN_DISTANCE above the
        // floor contact) and reports grounded.
        let world = floor_and_wall_world();
        let capsule = agent_capsule();
        let dt = 1.0 / 60.0;
        let gravity = -20.0;

        // Start a little above rest so gravity + ground-stick pull it down.
        let mut pos = Vec3::new(-1.0, rest_height(&capsule) + 0.2, 0.0);
        let mut vertical = 0.0;
        let mut grounded = false;

        for _ in 0..120 {
            let mut knockback = Vec3::ZERO;
            let result = collide_and_slide(
                &CombinedCollisionWorld::static_only(&world, MovingBody::Npc),
                &capsule,
                pos,
                GroundRef::World,
                &AgentMotion::default(),
                vertical,
                &mut knockback,
                postretro_collision::EnvironmentView::level_only(gravity),
                dt,
            );
            pos = result.position;
            vertical = result.velocity.y;
            grounded = result.ground.is_grounded();
        }

        assert!(grounded, "agent should be grounded on the floor");
        let expected = rest_height(&capsule);
        assert!(
            (pos.y - expected).abs() < 1e-3,
            "rest height should be half_height + radius + SKIN_DISTANCE = {expected}, got {}",
            pos.y
        );
    }
}
