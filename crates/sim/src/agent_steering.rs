// Navigation-agent steering, one step per scheduled agent per tick: refresh
// paths under a replan budget, steer along the current path with lookahead,
// separate from crowding neighbors, and move each agent through the world,
// movers included, via the agent controller.
//
// This is the primary production caller for the route query
// (`nav::find_path_from_in`) and the agent component; Ai reachability and
// `combat_positioning` query routes too. It owns the replan policy (a budget
// that scales with demand, admitted gate-owed first, then target drift, then
// staleness), the waypoint-following loop and the O(n²) separation pass. The
// AI tick schedule says how each agent steps (`AgentStep`): a step spanning
// one or more ticks, or carry only, through `carry_without_step`. Siblings take
// the ticks path steering does not: `pin_escape` walks a pinned agent clear of
// a mover, `mover_link` boards, rides and exits lifts, and `corpse` moves the
// dead. The capsule sweep, carry and displacement live in
// `movement::agent_motion`.
//
// See: context/lib/build_pipeline.md §Navigation bake (pathfinding query surface)
//      context/lib/entity_model.md §7 (collision), §5 (fixed-tick game logic)
//      context/lib/movement.md §1 (custom-kinematic capsule, collision-only)

use glam::Vec3;

use crate::body_spacing::{BodySnapshot, agent_body, takes_up_space};
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::kinematic_mover::AgentMoverPair;
#[cfg(any(test, feature = "test-support"))]
use crate::movement::MovementCollisionSource;
use crate::movement::agent_motion::{
    AgentCapsule, carried_by_mover, carry_without_step, collide_and_slide_in_parts, escape_slide,
    space_from_players,
};
use crate::movement::body_spacing::{BodySize, NearBodies, min_body_distance};
use crate::nav::{NavGate, NavGraph, NavScratch, NavStart, distance_xz, find_path_from_in};
use postretro_collision::EnvironmentView;
use postretro_entities::components::agent::{AgentComponent, ArrivalLeash};
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry, Transform};

mod corpse;
mod mover_link;
mod pin_escape;

mod tick_diagnostics {
    /// The fewest agents that may recompute a path in a single tick: the
    /// budget whenever at most `REPLAN_BUDGET_PER_TICK × REPLAN_FAIR_WAIT_TICKS`
    /// agents are owed a replan. Above that, [`replan_budget`] scales with
    /// demand.
    pub const REPLAN_BUDGET_PER_TICK: u32 = 4;

    /// The wait the scaled budget aims to give every owed agent: 6 ticks,
    /// about 100 ms.
    pub const REPLAN_FAIR_WAIT_TICKS: u32 = 6;

    /// This tick's replan budget for `owed` agents owed a replan in any tier:
    /// `max(4, ⌈owed / 6⌉)`, so route-query cost grows with the crowd and no
    /// owed agent waits much past the fair wait.
    pub fn replan_budget(owed: usize) -> u32 {
        let owed = u32::try_from(owed).unwrap_or(u32::MAX);
        REPLAN_BUDGET_PER_TICK.max(owed.div_ceil(REPLAN_FAIR_WAIT_TICKS))
    }

    /// Ticks an agent must wait between path recomputations for the same
    /// destination, including retries after a failed plan.
    pub const REPLAN_STALENESS_TICKS: u32 = 30;

    /// Observable result of one steering tick. `replans` makes the per-tick
    /// replan bound testable.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct AgentTickResult {
        pub replans: u32,
        /// This tick's replan budget, from the agents owed a replan.
        pub budget: u32,
    }
}

#[cfg(any(test, feature = "test-support"))]
pub use tick_diagnostics::{
    AgentTickResult, REPLAN_BUDGET_PER_TICK, REPLAN_FAIR_WAIT_TICKS, REPLAN_STALENESS_TICKS,
    replan_budget,
};
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) use tick_diagnostics::{AgentTickResult, REPLAN_STALENESS_TICKS, replan_budget};

/// What one agent's steering does this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentStep {
    /// Its own step, spanning this many fixed ticks (at least 1): steering,
    /// separation, replans and the capsule sweep run once with `dt` scaled by
    /// the span. A step of 1 is the ordinary tick.
    Ticks(u32),
    /// No step of its own this tick: its mover carries it and doors push it,
    /// and nothing else moves (`carry_without_step`).
    CarryOnly,
}

/// The longest step a schedule may ask of steering, in ticks: one dormant
/// decide interval (2 s). A dormant agent's steps span one dormant interval at
/// most, so the bound only contains a schedule's error: the knockback decay's
/// power and the sweep's part count never see more.
pub const MAX_STEP_TICKS: u32 = crate::npc_tiers::MOVE_DOWN_HOLD_TICKS as u32;

/// Which agents step this tick and over how many ticks: the AI tick schedule's
/// answer for each agent. Every agent not scheduled steps every tick.
#[derive(Clone, Copy)]
pub struct AgentSteps<'a> {
    schedule: Option<&'a dyn Fn(EntityId) -> AgentStep>,
    rank: Option<&'a dyn Fn(EntityId) -> u8>,
}

impl<'a> AgentSteps<'a> {
    /// Every agent steps every tick.
    pub const EVERY_TICK: AgentSteps<'static> = AgentSteps {
        schedule: None,
        rank: None,
    };

    pub fn scheduled(schedule: &'a dyn Fn(EntityId) -> AgentStep) -> Self {
        Self {
            schedule: Some(schedule),
            rank: None,
        }
    }

    /// [`Self::scheduled`] with each agent's NPC tier rank (higher first),
    /// the replan budget's key after a leap's pacing within each replan tier.
    pub fn ranked(
        schedule: &'a dyn Fn(EntityId) -> AgentStep,
        rank: &'a dyn Fn(EntityId) -> u8,
    ) -> Self {
        Self {
            schedule: Some(schedule),
            rank: Some(rank),
        }
    }

    fn rank(&self, id: EntityId) -> u8 {
        self.rank.map_or(0, |rank| rank(id))
    }

    fn step(&self, id: EntityId) -> AgentStep {
        match self
            .schedule
            .map_or(AgentStep::Ticks(1), |schedule| schedule(id))
        {
            AgentStep::Ticks(ticks) => AgentStep::Ticks(ticks.clamp(1, MAX_STEP_TICKS)),
            AgentStep::CarryOnly => AgentStep::CarryOnly,
        }
    }
}

/// Arrival radius as a multiple of the agent capsule radius. The cursor advances
/// to the next waypoint once the agent is within `ARRIVAL_RADIUS_FACTOR * radius`
/// of the current one (XZ); the destination counts as reached within the same
/// band of the final waypoint. Derived from the capsule, not a magic constant,
/// so a fatter agent gets a proportionally wider acceptance window.
const ARRIVAL_RADIUS_FACTOR: f32 = 1.5;

/// Arrival-slowdown radius as a multiple of the agent capsule radius. This is
/// deliberately larger than the hard-stop radius (`ARRIVAL_RADIUS_FACTOR`) so
/// easing happens before `arrived` zeroes the final low-speed tail.
const ARRIVAL_SLOWDOWN_RADIUS_FACTOR: f32 = 7.0;

/// Speed floor, as a fraction of the steered speed, for an agent inside its
/// final arrival band that its [`ArrivalLeash`] still holds short. Arrival
/// easing scales speed by distance to the destination, which tends to zero
/// at the destination; without the floor a leashed agent would creep ever
/// slower toward the point that satisfies its leash.
const LEASH_PRESS_SPEED_FRACTION: f32 = 0.25;

/// Slack on an [`ArrivalLeash`] radius, in world units, so a destination
/// placed exactly on the leash still satisfies it after float rounding.
const LEASH_TOLERANCE: f32 = 0.01;

/// How near its destination a paced agent ([`AgentComponent::arrive_in_s`])
/// counts as arrived, in world units: on the spot, give or take float
/// rounding. Its last paced step lands there, so it needs no arrival band.
const PACED_ARRIVAL_TOLERANCE: f32 = 0.01;

/// Tight collision-scale acceptance band for a mandatory clearance vertex: two
/// skins, one for the collision-tangent target and one for the fixed-tick landing
/// slop. Landing THIS band means the agent is essentially on the vertex, and on
/// that tick [`goal_speed`] zeroes `steer_velocity` to re-establish the outgoing
/// safe chord (heading restart) before rounding the corner.
///
/// It is NOT the only way to advance past a mandatory vertex, though: a chasing
/// agent on a live heading rarely lands a sub-skin band exactly, so requiring it
/// would let the agent creep toward an unreachable point forever (a permanent
/// silent stall). The cursor also advances once the agent has PASSED the vertex
/// plane toward the next waypoint while inside the ordinary arrival band — it has
/// rounded the corner — see [`mandatory_waypoint_cleared`]. The clearance intent
/// is preserved (the plane runs through the vertex, so the agent cannot cut back
/// inside the corner disk) without making progress hostage to sub-skin precision.
///
/// Intermediate mandatory vertices are traversed at the full steered speed
/// ([`AgentComponent::steered_speed`]), with no arrival throttle — they are
/// corners to round, not points to settle onto. But near the
/// vertex the goal-projected forward progress can still legitimately be small for
/// a tick or two: the heading-restart zeroing above resets the speed to re-accel
/// from zero, and a hard full-speed turn advances mostly sideways. So while an
/// agent is inside a mandatory vertex's arrival band the stuck detector measures
/// progress against a much smaller easing floor rather than accumulating against
/// the absolute floor (see [`update_stuck_ticks`]) — bounded suppression: a
/// genuine no-progress wedge at the vertex still escalates to tangent recovery.
const MANDATORY_WAYPOINT_ARRIVAL_RADIUS: f32 = 2.0 * crate::collision::SKIN_DISTANCE;

/// Goal-projected progress floor used while an agent is inside a mandatory
/// clearance vertex's arrival band. Rounding a mandatory vertex at full speed can
/// briefly show tiny forward progress — the heading-restart zeroing re-accelerates
/// from zero, and a hard turn advances mostly sideways — so measuring against the
/// absolute `STUCK_PROGRESS_EPSILON` floor would false-trip stuck recovery on a
/// legitimate corner turn. This far smaller floor still distinguishes a legitimate
/// turn — which always makes some positive progress — from a genuine WEDGE that
/// consumes all motion (progress ~= 0), so the suppression is bounded and a real
/// wedge escalates to recovery.
const MANDATORY_EASING_PROGRESS_EPSILON: f32 = STUCK_PROGRESS_EPSILON * 0.05;

/// Path-following acceleration/deceleration as "top-speed changes per second".
/// A value above 1 spans multiple fixed ticks while still letting agents brake
/// down through the short arrival band.
const STEERING_ACCEL_PER_SPEED: f32 = 8.0;

/// Maximum path-following heading rotation, in radians/sec.
pub const MAX_TURN_RATE: f32 = std::f32::consts::TAU;

/// Corridor lookahead as a multiple of the agent capsule radius. This exceeds
/// the waypoint-reached radius so agents can lead a corner, but stays below the
/// project fixtures' typical corridor segment length.
const LOOKAHEAD_DISTANCE_RADIUS_FACTOR: f32 = 3.0;

/// Shared zero-length XZ guard, matching the AI facing precedent.
const MIN_XZ_LEN_SQ: f32 = 1e-8;

/// Consecutive no-progress intent ticks before the steering system starts a
/// bounded tangent-slide recovery window.
const STUCK_TICKS_THRESHOLD: u32 = 20;

/// Number of ticks to keep the deterministic lateral recovery bias active.
const UNSTICK_WINDOW: u32 = 10;

/// Minimum requested path-following speed that counts as "the agent intends to
/// move." Speeds below this are arrival/idle tails, not stuck evidence.
const STUCK_INTENT_SPEED_EPSILON: f32 = 0.05;

/// Base absolute progress floor for mandatory-waypoint easing. Ordinary
/// segments scale with intended travel; this stays distinct from the
/// intent-speed gate because cornering can permit only tiny real movement.
const STUCK_PROGRESS_EPSILON: f32 = 0.005;

/// Fraction of the requested per-tick travel that an ordinary path segment must
/// achieve before it counts as useful goal progress. This scales the detector
/// with author-defined movement speed and arrival easing while still treating a
/// blocked agent's near-zero movement as stuck.
const STUCK_PROGRESS_INTENT_FRACTION: f32 = 0.1;

/// Weight of the +90deg XZ tangent relative to the retained goal component
/// during recovery.
const TANGENT_BIAS: f32 = 1.0;

/// World-space XZ distance the LIVE destination may drift from the position the
/// current plan was built for (`planned_destination`) before [`tick`] wants a
/// fresh path. The comparison is CUMULATIVE drift-from-the-plan, never a
/// successive per-call delta: a destination that creeps a little each tick (a
/// chased, moving player) accrues drift against the one stored plan and only
/// crosses this band after several ticks, so a moving target cannot force a
/// replan EVERY tick and defeat the per-tick replan budget.
///
/// Sized to roughly the agent's arrival band (`ARRIVAL_RADIUS_FACTOR * radius`,
/// ~0.5 m for the canonical 0.35 m agent): a plan stays valid while the goal is
/// within about one acceptance radius of where it was planned for — close enough
/// that the existing waypoints still lead the agent to the goal. The staleness
/// window ([`REPLAN_STALENESS_TICKS`]) refreshes the path regardless; this only
/// governs how promptly a genuinely-moved goal earns an earlier replan. Replaces
/// the former successive-delta epsilon, which wiped the path on every change and
/// froze chasers beyond the budget when the target moved.
const REPLAN_DEST_THRESHOLD: f32 = 0.5;

/// Separation radius as a multiple of the agent capsule radius, measured between
/// capsule centers. Two agents push apart when their center distance is below
/// `radius_a + radius_b` (capsules overlap) OR below this comfort band — a soft
/// personal-space cushion that resolves crowding before contact.
const SEPARATION_RADIUS_FACTOR: f32 = 2.5;

/// Strength of the separation push relative to the agent's steered top speed
/// ([`AgentComponent::steered_speed`]), so an activity's `speed` changes only
/// the pace of path steering, not its shape. The
/// summed neighbor-avoidance vector is clamped to this fraction of top speed so
/// separation nudges agents apart without overwhelming goal-directed steering.
const SEPARATION_STRENGTH: f32 = 0.6;

/// Read-back of one agent's path-following state. The `postretro-ai` policy
/// tick (`crates/ai/src/lib.rs`) reads this to decide AI behavior; every field
/// is derived from the live component, never recomputed here.
///
/// The steering-API surface (`set_destination`/`clear_destination`/`path_state`
/// and this struct) is consumed by that tick, which drives
/// `set_destination`/`clear_destination` per chasing enemy and reads
/// `path_state` for arrival/blocked.
///
/// A re-issued destination NEVER wipes the path: [`set_destination`] only
/// records the new target, and [`tick`] is the sole place the path is rebuilt,
/// under the per-tick replan budget. An agent that wants a fresh route but loses
/// the budget race keeps `has_path` true and keeps following its last (stale)
/// route — stale-but-moving, not frozen.
///
/// Plan-pending state: `has_destination && !has_path && !blocked && !arrived`
/// therefore means the agent has a destination but has not yet landed its FIRST
/// plan (it is waiting for a replan-budget slot) — not stuck, and not a chaser
/// mid-pursuit (which retains its path). A genuinely unroutable agent reads
/// `blocked`; an idle one reads `!has_destination`.
///
/// `blocked` implies `!has_path` by construction: a FAILED path refresh keeps
/// the previous route (stale-but-moving) rather than wiping it, so `blocked`
/// only latches when the agent holds no path at all — its destination is
/// genuinely unroutable from where it stands (endpoints are snap-resolved by
/// the route query, so the eroded wall margin never causes this), or a mover
/// closed the route ahead. The blocked state is transient by design: retries
/// ride the replan cooldown, a gate or link opening, and the
/// drift/topology/direct-routable admission clauses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AgentPathState {
    /// The agent currently has a destination set (`Some`).
    pub has_destination: bool,
    /// The agent holds a non-empty path toward that destination.
    pub has_path: bool,
    /// The agent reached its destination (within the arrival radius).
    pub arrived: bool,
    /// The agent has a destination but pathfinding found no route to it AND it
    /// holds no path to keep following (see the struct doc: a failed refresh
    /// keeps the previous route, so `blocked` implies `!has_path`).
    pub blocked: bool,
    /// XZ distance from the agent's current position to its destination.
    /// `0.0` when there is no destination.
    pub distance_to_destination: f32,
    /// Current agent position (capsule center, world space).
    pub position: Vec3,
    /// Live agent velocity (world space) after the last tick: path steering
    /// plus the knockback layer below.
    pub velocity: Vec3,
    /// The external layer of `velocity` path steering never replaces
    /// ([`AgentComponent::knockback_velocity`]). Nonzero while a hit's impulse
    /// remains.
    pub knockback_velocity: Vec3,
    /// The agent is off the ground (`GroundRef::Airborne`).
    pub airborne: bool,
}

impl AgentPathState {
    /// The agent's own travel: `velocity` without its knockback layer. Facing
    /// and stride selection read this, so a hit never steers either.
    pub fn steering_velocity(&self) -> Vec3 {
        self.velocity - self.knockback_velocity
    }
}

/// Set (or replace) an agent's destination.
///
/// Records `destination = pos` and NOTHING destructive. The path, waypoint
/// cursor, `planned_destination`, replan cooldown, and the `arrived`/`blocked`
/// flags are all PRESERVED — the path is the only thing keeping an agent moving
/// between replans, so re-issuing the destination must never wipe it. WHEN to
/// replan is decided solely by [`tick`], which compares the live `destination`
/// against the position the current plan was built for (`planned_destination`)
/// and rebuilds the path under the per-tick replan budget. This function only
/// updates the target; it does not touch the plan.
///
/// This decoupling is the crux of the chase loop: the `postretro-ai` policy
/// tick (`crates/ai/src/lib.rs`) re-issues the player's position EVERY tick
/// while chasing. If this wiped the path on each change, chasers beyond the
/// per-tick replan budget would end the tick with an empty path and freeze;
/// preserving the path lets them keep following their last route
/// (stale-but-moving) until a budget slot frees up. It also stops a transient
/// call from clearing `blocked` before the tick's blocked-warn can observe it.
///
/// A non-finite `pos` is rejected as a silent no-op (matching the route query's
/// finiteness guard) so a NaN/inf target never enters the steering state. Also a
/// silent no-op when the entity has no agent component.
pub fn set_destination(registry: &mut EntityRegistry, agent: EntityId, pos: Vec3) {
    write_destination(registry, agent, pos, None, None);
}

/// [`set_destination`] for a `leap`, with a deadline: the agent should stand
/// on `pos` `arrive_in_s` seconds from this tick's steering. Steering paces
/// it to cover the path left in the whole ticks left, never above its
/// steered speed, with no arrival easing or arrival band, so it lands on
/// `pos` on time and holds there. `None`, or a non-finite deadline, steers
/// at the steered speed with the ordinary arrival. Either way crowding and
/// stuck recovery push it at its base speed ([`AgentComponent::paced`]). A
/// `leap` rewrites it every tick (`entity_model.md` §7c, Engaged motion).
pub fn set_destination_paced(
    registry: &mut EntityRegistry,
    agent: EntityId,
    pos: Vec3,
    arrive_in_s: Option<f32>,
) {
    write_destination(
        registry,
        agent,
        pos,
        None,
        Some(arrive_in_s.filter(|seconds| seconds.is_finite())),
    );
}

/// [`set_destination`] with an [`ArrivalLeash`]: the agent counts `pos`
/// reached only once it also stands within the leash. `None` drops any leash
/// a previous call set. A non-finite or negative leash is dropped the same
/// way, so the arrival falls back to the destination's band alone.
///
/// The AI pass leashes a chaser bound for a combat slot to its target, so the
/// slot's arrival band never parks it outside the slot's ring.
pub fn set_destination_leashed(
    registry: &mut EntityRegistry,
    agent: EntityId,
    pos: Vec3,
    leash: Option<ArrivalLeash>,
) {
    write_destination(registry, agent, pos, leash, None);
}

/// `pace` is `Some(deadline)` for a leap's spot, `None` for anything else.
fn write_destination(
    registry: &mut EntityRegistry,
    agent: EntityId,
    pos: Vec3,
    leash: Option<ArrivalLeash>,
    pace: Option<Option<f32>>,
) {
    if !pos.is_finite() {
        return;
    }
    let leash = leash.filter(|leash| leash.anchor.is_finite() && leash.radius >= 0.0);
    let Ok(component) = registry.get_component::<AgentComponent>(agent) else {
        return;
    };
    // Record the target only; the plan (path/cursor/planned_destination/cooldown/
    // arrived/blocked) is left intact. `tick` owns the replan decision and is the
    // sole place the path is rebuilt.
    let mut updated = component.clone();
    updated.destination = Some(pos);
    if leash.is_none() {
        updated.leash_settled = false;
    }
    // A leash dropped for a destination it could not be met at returns once
    // the destination moves on, as a replan would.
    if leash.is_none()
        || updated
            .leash_waived_at
            .is_some_and(|waived| distance_xz(waived, pos) > REPLAN_DEST_THRESHOLD)
    {
        updated.leash_waived_at = None;
    }
    updated.arrival_leash = leash;
    updated.arrive_in_s = pace.flatten();
    updated.paced = pace.is_some();
    let _ = registry.set_component(agent, updated);
}

/// Clear an agent's destination: drops the path and stops the agent (it keeps
/// its grounded state but no longer steers). No-op when the entity has no agent
/// component.
pub fn clear_destination(registry: &mut EntityRegistry, agent: EntityId) {
    let Ok(component) = registry.get_component::<AgentComponent>(agent) else {
        return;
    };
    let mut updated = component.clone();
    updated.destination = None;
    updated.arrival_leash = None;
    updated.leash_settled = false;
    updated.leash_waived_at = None;
    updated.arrive_in_s = None;
    updated.paced = false;
    updated.planned_destination = None;
    updated.path.clear();
    updated.path_crossings.clear();
    updated.planned_ride = None;
    updated.mandatory_waypoints.clear();
    updated.waypoint_cursor = 0;
    updated.steer_velocity = Vec3::ZERO;
    updated.stuck_ticks = 0;
    updated.unstick_window_remaining = 0;
    updated.replan_cooldown_ticks = 0;
    updated.arrived = false;
    updated.blocked = false;
    let _ = registry.set_component(agent, updated);
}

/// Set the multiplier the active behavior activity puts on an agent's base
/// `move_speed` for path steering. The AI pass writes it from its
/// post-transition path on each run, so steering, which runs after AI, moves
/// under an activity's `speed` from the tick it is entered through the tick
/// before it is left. Writes only on change; a silent no-op for an entity with
/// no agent component or a non-finite or non-positive multiplier.
pub fn set_activity_speed(registry: &mut EntityRegistry, agent: EntityId, multiplier: f32) {
    if !multiplier.is_finite() || multiplier <= 0.0 {
        return;
    }
    let Ok(component) = registry.get_component::<AgentComponent>(agent) else {
        return;
    };
    if component.activity_speed == multiplier {
        return;
    }
    let mut updated = component.clone();
    updated.activity_speed = multiplier;
    let _ = registry.set_component(agent, updated);
}

/// Read one agent's path-following state. Returns `None` when the entity has no
/// agent component (or is stale). The position is read from the agent's
/// `Transform`; the rest from the agent component.
pub fn path_state(registry: &EntityRegistry, agent: EntityId) -> Option<AgentPathState> {
    let component = registry.get_component::<AgentComponent>(agent).ok()?;
    let position = registry
        .get_component::<Transform>(agent)
        .map(|t| t.position)
        .unwrap_or(Vec3::ZERO);
    let distance_to_destination = component
        .destination
        .map(|dest| distance_xz(position, dest))
        .unwrap_or(0.0);
    Some(AgentPathState {
        has_destination: component.destination.is_some(),
        has_path: !component.path.is_empty(),
        arrived: component.arrived,
        blocked: component.blocked,
        distance_to_destination,
        position,
        velocity: component.velocity,
        knockback_velocity: component.knockback_velocity,
        airborne: !component.ground.is_grounded(),
    })
}

/// One agent's start-of-tick snapshot for the order-independent separation pass.
/// Positions are sampled BEFORE any agent moves so neighbor avoidance reads a
/// consistent frame (agent A's push from B uses the same B position B's push
/// from A uses), making the pass independent of iteration order.
#[derive(Clone, Copy)]
struct AgentSnapshot {
    id: EntityId,
    position: Vec3,
    radius: f32,
    /// Centre to head: neighbors one floor apart do not crowd each other.
    half_extent: f32,
}

/// Per-tick agent steering. For every agent with a destination: refresh its path
/// under the replan budget + staleness gate, steer toward the path/lookahead target,
/// add the separation term, move through the world via the agent controller,
/// advance the waypoint cursor on arrival, and set arrived/blocked.
///
/// `collision` is the static world plus the tick's movers, or a bare
/// `CollisionWorld` for a level or test without them.
/// `nav_graph` is `None` when the loaded map has no navmesh bake; agents then
/// cannot plan (every destination resolves to blocked). `environment` is the level
/// gravity plus installed volumes; each agent resolves its own gravity from it at
/// its tick-start position. `dt` is the fixed tick delta.
///
/// Returns the count of agents that recomputed a path this tick, bounded by
/// that tick's [`replan_budget`], and the budget itself.
///
/// `tick` steps every agent every tick ([`AgentSteps::EVERY_TICK`]);
/// [`tick_with_steps`] takes an AI tick schedule.
#[cfg(any(test, feature = "test-support"))]
pub fn tick(
    registry: &mut EntityRegistry,
    collision: &impl MovementCollisionSource,
    nav_graph: Option<&NavGraph>,
    environment: EnvironmentView<'_>,
    dt: f32,
) -> AgentTickResult {
    let collision = collision.combined_collision(MovingBody::Npc);
    tick_impl(
        registry,
        &collision,
        nav_graph,
        MoverPins::NONE,
        AgentSteps::EVERY_TICK,
        &mut Vec::new(),
        environment,
        dt,
    )
}

/// [`tick`] under an AI tick schedule: each agent steps as `steps` says.
#[cfg(any(test, feature = "test-support"))]
pub fn tick_with_steps(
    registry: &mut EntityRegistry,
    collision: &impl MovementCollisionSource,
    nav_graph: Option<&NavGraph>,
    steps: AgentSteps<'_>,
    environment: EnvironmentView<'_>,
    dt: f32,
) -> AgentTickResult {
    let collision = collision.combined_collision(MovingBody::Npc);
    tick_impl(
        registry,
        &collision,
        nav_graph,
        MoverPins::NONE,
        steps,
        &mut Vec::new(),
        environment,
        dt,
    )
}

// The fixed tick's entry is crate-only; test harnesses outside the crate reach
// it through `test-support`, as the replan constants above.
mod fixed_tick {
    use super::*;

    /// [`tick`] for the fixed tick: it also hears which living agents movers
    /// yield to, and fills `corpse_yields` with the pairs the mover should now
    /// pass through. Empty in a tick with no pins, and allocates nothing then.
    #[allow(clippy::too_many_arguments)]
    pub fn tick_with_mover_pins(
        registry: &mut EntityRegistry,
        collision: &CombinedCollisionWorld<'_>,
        nav_graph: Option<&NavGraph>,
        pins: MoverPins<'_>,
        steps: AgentSteps<'_>,
        corpse_yields: &mut Vec<AgentMoverPair>,
        environment: EnvironmentView<'_>,
        dt: f32,
    ) -> AgentTickResult {
        tick_impl(
            registry,
            collision,
            nav_graph,
            pins,
            steps,
            corpse_yields,
            environment,
            dt,
        )
    }

    /// What steering hears from the tick's movers.
    #[derive(Clone, Copy)]
    pub struct MoverPins<'a> {
        /// The agents movers yielded to since the last blocking pass.
        pub yields: &'a [AgentMoverPair],
        pub gate: NavGate<'a>,
    }

    #[cfg(any(test, feature = "test-support"))]
    impl MoverPins<'_> {
        pub(in crate::agent_steering) const NONE: MoverPins<'static> = MoverPins {
            yields: &[],
            gate: NavGate::OPEN,
        };
    }
}

#[cfg(any(test, feature = "test-support"))]
pub use fixed_tick::{MoverPins, tick_with_mover_pins};
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) use fixed_tick::{MoverPins, tick_with_mover_pins};

#[allow(clippy::too_many_arguments)]
fn tick_impl(
    registry: &mut EntityRegistry,
    collision: &CombinedCollisionWorld<'_>,
    nav_graph: Option<&NavGraph>,
    pins: MoverPins<'_>,
    steps: AgentSteps<'_>,
    corpse_yields: &mut Vec<AgentMoverPair>,
    environment: EnvironmentView<'_>,
    dt: f32,
) -> AgentTickResult {
    let collision = &collision.for_body(MovingBody::Npc);
    pin_escape::plan_escapes(registry, collision, pins.yields, corpse_yields);
    let gate = pins.gate;

    // Start-of-tick position snapshot for separation. Built once, read by every
    // agent's neighbor pass, so the result is order-independent.
    let snapshot: Vec<AgentSnapshot> = registry
        .iter_with_kind(ComponentKind::Agent)
        .filter_map(|(id, value)| {
            if !takes_up_space(registry, id) {
                return None;
            }
            let ComponentValue::Agent(agent) = value else {
                return None;
            };
            let position = registry
                .get_component::<Transform>(id)
                .map(|t| t.position)
                .unwrap_or(Vec3::ZERO);
            Some(AgentSnapshot {
                id,
                position,
                radius: agent.radius,
                half_extent: agent.half_height() + agent.radius,
            })
        })
        .collect();
    // Players have already moved this tick, so an agent closes on where they
    // are and never ends its step inside their distance.
    let players = BodySnapshot::players(registry);

    // Admission pass: decide which agents may replan this tick, BEFORE any agent
    // moves, in three tiers under the one budget: agents a gate change owes a
    // replan (their route ahead closed, or they are blocked and a route may have
    // opened), then DRIFT-driven ones (the target genuinely moved or was never
    // planned), then STALENESS-only ones (a refresh of an essentially-unchanged
    // plan whose cooldown merely elapsed). A lower tier never crowds out a higher
    // one: a door docking across a route is answered before a moved target, and
    // a no-op refresh never takes the slot a drifted agent needed.
    //
    // Reads each agent's LIVE component (set/clear destination may have mutated it
    // after the snapshot) with the cooldown decremented exactly as the apply loop
    // will, so the two passes agree on each agent's verdict. Agents the ride code
    // will move this tick are left out, so every slot goes to an agent that
    // replans. Total admissions stay within this tick's `replan_budget`.
    let admission = admit_replans(registry, &snapshot, nav_graph, gate, collision, steps, dt);

    let mut replans = 0u32;
    // One route-search scratch for the pass's replans: it grows to the graph on
    // the first and is reused by the rest.
    let mut route_scratch = NavScratch::new();

    // Drive each agent. The snapshot holds the ids in slot order; we mutate one
    // agent at a time, reading its live component (set/clear destination may have
    // mutated it after the snapshot, which is fine — only positions are frozen).
    for (index, current) in snapshot.iter().enumerate() {
        let Ok(component) = registry.get_component::<AgentComponent>(current.id) else {
            continue;
        };
        let position = registry
            .get_component::<Transform>(current.id)
            .map(|t| t.position)
            .unwrap_or(current.position);
        let ticks = match steps.step(current.id) {
            AgentStep::Ticks(ticks) => ticks,
            AgentStep::CarryOnly => {
                let capsule = AgentCapsule {
                    radius: component.radius,
                    half_height: component.half_height(),
                    step_height: component.step_height,
                };
                let carried = carry_without_step(collision, &capsule, position, component.ground);
                // A gate change this agent's route ahead never touched is
                // settled between its steps too, as on a step: an agent not
                // owed takes the live generation every tick, so once owed it
                // never sorts ahead of agents owed before it (`admit_replans`).
                let settled = (component.gate_generation != gate.generation()
                    && !gate_change_owes_replan(component, position, nav_graph, gate))
                .then(|| {
                    let mut agent = component.clone();
                    agent.gate_generation = gate.generation();
                    agent
                });
                // The writes below fail only for a despawned agent, which has
                // nothing left to carry or settle.
                if let Some(agent) = settled {
                    let _ = registry.set_component(current.id, agent);
                }
                if carried != position
                    && let Ok(transform) = registry.get_component::<Transform>(current.id)
                {
                    let mut t = *transform;
                    t.position = carried;
                    let _ = registry.set_component(current.id, t);
                }
                continue;
            }
        };
        // The span this step covers: one tick, or a scheduled agent's whole
        // interval since its last step.
        let tick_dt = dt;
        let dt = tick_dt * ticks as f32;
        let mut agent = component.clone();
        // Horizontal steering is reconstructed each tick; preserve external
        // velocity separately, and update the carried vertical total for drag.
        // A step over several ticks moves at the ticks' mean knockback and
        // ends at the last tick's.
        agent.velocity -= agent.knockback_velocity;
        let knockback_travel = crate::movement::knockback::decay_steps(
            &mut agent.knockback_velocity,
            &agent.knockback,
            agent.ground.is_grounded(),
            tick_dt,
            ticks,
        );
        agent.velocity += agent.knockback_velocity;
        let knocked = agent.knockback_velocity != Vec3::ZERO;
        let control = if knocked {
            agent.knockback.control
        } else {
            1.0
        };

        // Tick down the staleness cooldown regardless of what happens below.
        agent.replan_cooldown_ticks = agent.replan_cooldown_ticks.saturating_sub(ticks);
        // A drifted agent the budget passed over waits longer, which moves it
        // up the drift tier; anything else owes no drift wait.
        agent.drift_wait_ticks = if admission.drift_waiting[index] {
            agent.drift_wait_ticks.saturating_add(ticks)
        } else {
            0
        };
        // A gate change this agent's route ahead never touched is settled at once.
        if !gate_change_owes_replan(&agent, position, nav_graph, gate) {
            agent.gate_generation = gate.generation();
        }
        // Admission leaves out every agent the ride code takes, so this holds
        // only if the two ever disagree. An admitted agent then still takes the
        // live generation, or it would keep the head of the gate tier, which is
        // served longest owed first, while never replanning.
        let admitted_here = admission.admitted.contains(&current.id);
        let settle_if_diverted = |agent: &mut AgentComponent| {
            if admitted_here {
                agent.gate_generation = gate.generation();
            }
        };

        let near_players = players.near_body(current.id, &agent_body(&agent, position));

        if let Some((mover_id, walk)) = pin_escape::escape_velocity(
            current.id,
            &mut agent,
            position,
            collision,
            corpse_yields,
            dt,
            ticks,
        ) {
            settle_if_diverted(&mut agent);
            move_without_path(
                registry,
                collision,
                current.id,
                agent,
                position,
                walk,
                knockback_travel,
                Some(mover_id),
                &near_players,
                environment,
                dt,
            );
            continue;
        }

        let world = mover_link::RideWorld {
            gate,
            collision,
            dt,
            ticks,
        };
        let ride_walk = match mover_link::advance(&mut agent, position, world) {
            mover_link::RideStep::Free => None,
            mover_link::RideStep::Hold => Some(Vec3::ZERO),
            mover_link::RideStep::Walk(walk) => Some(walk),
        };
        if let Some(walk) = ride_walk {
            settle_if_diverted(&mut agent);
            move_without_path(
                registry,
                collision,
                current.id,
                agent,
                position,
                walk,
                knockback_travel,
                None,
                &near_players,
                environment,
                dt,
            );
            continue;
        }

        let Some(destination) = agent.destination else {
            // No destination: idle steering, but still run the shared capsule
            // settle path so spawned/stationary agents obey gravity and
            // ground-stick before they ever acquire aggro.
            agent.steer_velocity = Vec3::ZERO;
            agent.stuck_ticks = 0;
            agent.unstick_window_remaining = 0;
            let capsule = AgentCapsule {
                radius: agent.radius,
                half_height: agent.half_height(),
                step_height: agent.step_height,
            };
            let mut desired = knockback_travel;
            let shove = space_from_players(
                collision,
                &capsule,
                crate::body_spacing::agent_size(&agent),
                position,
                agent.ground,
                &mut desired,
                &mut agent.knockback_velocity,
                &near_players,
                dt,
            )
            .unwrap_or(Vec3::ZERO);
            let result = collide_and_slide_in_parts(
                collision,
                &capsule,
                position,
                agent.ground,
                desired,
                shove,
                agent.velocity.y,
                &mut agent.knockback_velocity,
                environment,
                dt,
                sweep_parts(desired + shove, agent.radius, dt, ticks),
            );
            agent.velocity = result.velocity;
            agent.ground = result.ground;
            if let Some(overlap) = &result.overlap {
                crate::sim::report_static_overlap(
                    collision.static_world,
                    registry,
                    current.id,
                    overlap,
                );
            }
            if let Ok(transform) = registry.get_component::<Transform>(current.id) {
                let mut t = *transform;
                t.position = result.position;
                let _ = registry.set_component(current.id, t);
            }
            let _ = registry.set_component(current.id, agent);
            continue;
        };

        // Whether this agent replans this tick was decided by the prioritized
        // admission pass above (gate-owed, then drift-driven, then
        // staleness-only, capped at the budget) — the ONLY place the path is
        // (re)built. An agent that WANTED a replan but lost the prioritized race
        // is simply not in `admission.admitted`.
        if admitted_here {
            // Admitted: rebuild the path now.
            replans += 1;
            agent.replan_cooldown_ticks = REPLAN_STALENESS_TICKS;
            agent.planned_destination = Some(destination);
            agent.gate_generation = gate.generation();
            let from = NavStart {
                position,
                ground: agent.ground,
                height: agent.height,
            };
            match nav_graph.and_then(|graph| {
                find_path_from_in(&mut route_scratch, graph, gate, from, destination)
            }) {
                Some(path) => {
                    agent.path_crossings.clear();
                    agent.path_crossings.extend_from_slice(path.crossings());
                    agent.planned_ride = path.ride();
                    (agent.path, agent.mandatory_waypoints) = path.into_parts();
                    agent.waypoint_cursor = 0;
                    agent.arrived = false;
                    agent.blocked = false;
                }
                None => {
                    // No route from the current position. The route query
                    // already snaps eroded-band endpoints onto the graph, so
                    // this is a GENUINE no-route (a disconnected or far-off-mesh
                    // destination, a mover closing the way, or a map with no
                    // navmesh at all), never a mere near-wall wobble. Path
                    // failure must stay TRANSIENT: a still-moving existing path
                    // is KEPT — the agent follows its last good route
                    // (stale-but-moving) instead of freezing — and the cooldown
                    // (set above) gates the next retry, with a gate or link
                    // opening and the drift / topology / direct-routable
                    // admission clauses able to retry sooner. A completed path
                    // cannot provide that useful motion, though: discard its
                    // obsolete cursor/steering state and report the live
                    // destination as blocked rather than retaining a false
                    // arrived/has-path result.
                    //
                    // A kept path through a closed door, or over a lift that
                    // has left, is no route at all. One the mover closed only
                    // behind the agent still leads on.
                    if agent.arrived || route_ahead_closed(&agent, position, nav_graph, gate) {
                        agent.path.clear();
                        agent.path_crossings.clear();
                        agent.planned_ride = None;
                        agent.mandatory_waypoints.clear();
                        agent.waypoint_cursor = 0;
                        agent.arrived = false;
                        agent.steer_velocity = Vec3::ZERO;
                        agent.stuck_ticks = 0;
                        agent.unstick_window_remaining = 0;
                    }
                    // A pathless blocked agent holds position rather than
                    // marching into geometry toward the raw destination.
                    agent.blocked = agent.path.is_empty();
                }
            }
        }
        // An agent that WANTED a replan but lost the prioritized budget race this
        // tick keeps its existing `path` and `planned_destination` untouched, so
        // it follows its last route — stale-but-moving — instead of freezing. It
        // stays eligible: `planned_destination` is unchanged, so the drift test
        // (or the cooldown) still fires on its next step until a slot frees up.
        //
        // The one exception is a lift that has left the dock a walk across it
        // was planned at: path steering would carry the agent over the rim
        // until a slot frees. It gives up at once, as a planned ride does when
        // its lift leaves, and the search waits for admission. Only an agent
        // whose generation is unsettled can be owed this, so the test costs
        // nothing while gates stand still.
        if !admitted_here
            && agent.gate_generation != gate.generation()
            && nav_graph.is_some_and(|graph| {
                gate.closes_link_ahead(
                    graph,
                    &agent.path_crossings,
                    &agent.path,
                    agent.waypoint_cursor,
                    position,
                )
            })
        {
            mover_link::give_up_boarding(&mut agent);
        }

        // Compute the smoothed path-following velocity from the current path target.
        let arrival_radius = ARRIVAL_RADIUS_FACTOR * agent.radius;
        let slowdown_radius = ARRIVAL_SLOWDOWN_RADIUS_FACTOR * agent.radius;
        let goal_speed = goal_speed(&mut agent, position, arrival_radius, slowdown_radius, dt);
        // Is the agent inside a mandatory clearance vertex's arrival band this
        // tick? It rounds the vertex at full steered speed, but the heading-restart
        // zeroing and hard-turn geometry can make the goal-projected step briefly
        // small there — legitimate cornering rather than a wedge — so the stuck
        // detector must not accumulate against it (see below).
        let easing_onto_mandatory =
            easing_onto_mandatory_waypoint(&agent, position, arrival_radius);
        let steer_velocity = integrated_steer_velocity(
            &agent,
            position,
            goal_speed,
            STEERING_ACCEL_PER_SPEED * agent.steered_speed() * control,
            MAX_TURN_RATE * control,
            LOOKAHEAD_DISTANCE_RADIUS_FACTOR * agent.radius,
            dt,
        );
        agent.steer_velocity = steer_velocity;
        let mut desired = steer_velocity;

        // A carried rider's world motion is its mover's: no stuck evidence.
        let has_recovery_intent = !knocked
            && !carried_by_mover(collision, agent.ground)
            && has_stuck_recovery_intent(&agent, goal_speed, steer_velocity);
        if has_recovery_intent {
            if agent.unstick_window_remaining == 0 && agent.stuck_ticks >= STUCK_TICKS_THRESHOLD {
                // Fire recovery: clear the plan latch so the next step's
                // admission pass treats this agent as drift-driven (a forced,
                // budgeted replan from the wedged position), and open the
                // bounded tangent-bias window. A replan that FAILS during the
                // window keeps the existing path (see the replan block), so
                // the window keeps running on live steering intent — no
                // separate latch is needed to survive a failed forced replan.
                //
                // An agent its leash held short inside the arrival band
                // cannot get closer (the navmesh and the collision world
                // disagree near the destination), and replanning to the same
                // destination would press it there again: the band alone
                // decides its arrival until the destination moves on.
                if held_short_by_leash(&agent, position, arrival_radius) {
                    agent.leash_waived_at = agent.destination;
                }
                agent.planned_destination = None;
                agent.unstick_window_remaining = UNSTICK_WINDOW;
                agent.stuck_ticks = 0;
            }
        } else {
            // No live movement intent (idle tail, arrival, or a pathless
            // blocked agent): there is nothing for recovery to bias, so the
            // detector and any stale window reset. Blocked retries ride the
            // replan cooldown, not the recovery window.
            agent.stuck_ticks = 0;
            agent.unstick_window_remaining = 0;
        }
        let recovery_active_this_tick = agent.unstick_window_remaining > 0;
        // Safe to bias with `steer_velocity` unchecked: the sibling `else`
        // above zeroes the window the instant intent is lost, so a nonzero
        // window here means intent was live this tick, i.e. `steer_velocity`
        // is provably nonzero.
        if recovery_active_this_tick {
            desired += recovery_tangent_bias(steer_velocity, shove_speed(&agent));
            agent.unstick_window_remaining = agent.unstick_window_remaining.saturating_sub(ticks);
        }

        // Separation: sum pushes from every other agent whose capsule overlaps
        // or sits within the separation band, against the frozen snapshot. When
        // path-following intent exists, keep separation lateral/forward relative
        // to that intent so crowding cannot masquerade as a retreat.
        desired += separation_preserving_goal_progress(
            steer_velocity,
            separation(current, &agent, &snapshot),
        ) * control;

        // Clamp horizontal speed to the agent's steered top speed so the
        // combined (goal + separation) vector never drives faster than it.
        // Knockback joins after the clamp, so an activity's `speed` never
        // scales a shove.
        desired = clamp_xz_speed(desired, agent.steered_speed()) + knockback_travel;

        // Move through the world.
        let capsule = AgentCapsule {
            radius: agent.radius,
            half_height: agent.half_height(),
            step_height: agent.step_height,
        };
        let spaced = space_from_players(
            collision,
            &capsule,
            crate::body_spacing::agent_size(&agent),
            position,
            agent.ground,
            &mut desired,
            &mut agent.knockback_velocity,
            &near_players,
            dt,
        );
        let shove = spaced.unwrap_or(Vec3::ZERO);
        let result = collide_and_slide_in_parts(
            collision,
            &capsule,
            position,
            agent.ground,
            Vec3::new(desired.x, 0.0, desired.z),
            shove,
            agent.velocity.y,
            &mut agent.knockback_velocity,
            environment,
            dt,
            sweep_parts(desired + shove, agent.radius, dt, ticks),
        );

        agent.velocity = result.velocity;
        agent.ground = result.ground;
        if let Some(overlap) = &result.overlap {
            crate::sim::report_static_overlap(
                collision.static_world,
                registry,
                current.id,
                overlap,
            );
        }
        // A door sliding across the way stalls the agent until it docks. That is
        // a wait, not a wedge: recovery would shove the agent sideways past its
        // line to the goal each window, reversing its travel and its facing,
        // while the door clears the way by itself. Only a door navigation
        // watches and that rests at its stops is sure to dock; a spinner or a
        // mover that never rests may wall the agent forever, so it stays an
        // obstacle to recover from. The count holds rather than resets, so a
        // real wedge beside the door still escalates once the door docks.
        let waiting_on_door = result
            .walled_by_moving_mover
            .is_some_and(|mover_id| gate.rests_at_stops(mover_id));
        // Standing at the distance from the player it is after is where the
        // chase ends, not a wedge: recovery would circle it round them between
        // attacks. A player merely in the way stays an obstacle to go round.
        let waiting_on_player = spaced.is_some()
            && as_near_as_players_allow(
                crate::body_spacing::agent_size(&agent),
                result.position,
                destination,
                arrival_radius,
                &near_players,
            );
        if waiting_on_door || waiting_on_player {
            agent.unstick_window_remaining = 0;
        } else if !recovery_active_this_tick {
            update_stuck_ticks(
                &mut agent,
                position,
                result.position,
                steer_velocity,
                goal_speed * dt,
                has_recovery_intent,
                easing_onto_mandatory,
                ticks,
            );
        }

        // Write back the resolved position and the updated agent state.
        if let Ok(transform) = registry.get_component::<Transform>(current.id) {
            let mut t = *transform;
            t.position = result.position;
            let _ = registry.set_component(current.id, t);
        }
        let _ = registry.set_component(current.id, agent);
    }

    corpse::tick_corpses(registry, collision, environment, dt);

    AgentTickResult {
        replans,
        budget: admission.budget,
    }
}

/// How many parts a step spanning `ticks` sweeps in: enough that no part
/// travels further horizontally than the capsule's radius, so stairs and
/// crests meet one step-up or snap per part, and never more than one a tick.
/// A body at rest, or an ordinary tick, sweeps once.
fn sweep_parts(velocity: Vec3, radius: f32, dt: f32, ticks: u32) -> u32 {
    if ticks <= 1 || radius <= 0.0 {
        return 1;
    }
    let travel = xz_length(velocity) * dt;
    ((travel / radius).ceil() as u32).clamp(1, ticks)
}

/// Move an agent that follows no path this tick: stepping clear of `escaping`, or
/// riding a mover. Steering state rests, so neither reads as stuck. A body
/// stepping clear of a mover ignores players: spacing must never hold it there.
#[allow(clippy::too_many_arguments)]
fn move_without_path(
    registry: &mut EntityRegistry,
    collision: &CombinedCollisionWorld<'_>,
    id: EntityId,
    mut agent: AgentComponent,
    position: Vec3,
    walk: Vec3,
    knockback_travel: Vec3,
    escaping: Option<u32>,
    near_players: &NearBodies,
    environment: EnvironmentView<'_>,
    dt: f32,
) {
    agent.steer_velocity = Vec3::ZERO;
    agent.stuck_ticks = 0;
    agent.unstick_window_remaining = 0;
    let capsule = AgentCapsule {
        radius: agent.radius,
        half_height: agent.half_height(),
        step_height: agent.step_height,
    };
    let mut desired = walk + knockback_travel;
    let vertical = agent.velocity.y;
    let result = match escaping {
        Some(mover_id) => escape_slide(
            collision,
            &capsule,
            position,
            agent.ground,
            mover_id,
            desired,
            vertical,
            &mut agent.knockback_velocity,
            environment,
            dt,
        ),
        None => {
            let shove = space_from_players(
                collision,
                &capsule,
                crate::body_spacing::agent_size(&agent),
                position,
                agent.ground,
                &mut desired,
                &mut agent.knockback_velocity,
                near_players,
                dt,
            )
            .unwrap_or(Vec3::ZERO);
            collide_and_slide_in_parts(
                collision,
                &capsule,
                position,
                agent.ground,
                desired,
                shove,
                vertical,
                &mut agent.knockback_velocity,
                environment,
                dt,
                1,
            )
        }
    };
    agent.velocity = result.velocity;
    agent.ground = result.ground;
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

/// Decide which agents replan this tick under the per-tick budget,
/// [`replan_budget`] of the agents owed a replan in any tier. Returns the
/// admitted ids, at most that budget, and the drift-driven agents it passed
/// over. Within each tier a leap's spot goes first, then the higher NPC tier
/// (the steps' rank); the gate tier keys them after its generation. Admission
/// runs tier by tier:
///
/// 1. GATE-owed: a dock change closed a crossing still ahead on the agent's
///    route, or the agent is latched `blocked` and a gate or link has opened
///    since it last planned (see [`gate_change_owes_replan`]). Served longest
///    owed first: ascending `gate_generation`, slot order within one.
/// 2. DRIFT-driven: no plan yet (`planned_destination` is `None`), the live
///    destination has drifted more than [`REPLAN_DEST_THRESHOLD`] (XZ) from the
///    position the plan was built for, it resolves to different nav topology,
///    or a blocked agent's destination now shares its start region. Served
///    agents bound for a leap's spot first ([`AgentComponent::paced`]: each
///    tick it waits without a route loses a tick of flight at its cap), then
///    longest waiting first: descending `drift_wait_ticks`, slot order within
///    one. Without that, a crowd whose demand fills the budget every tick (a
///    strafing wave re-aims constantly) served the same low slots each tick
///    and held a late-spawned chaser on a stale route for seconds.
/// 3. STALENESS-only: the cooldown elapsed (`replan_cooldown_ticks == 0` after
///    this tick's decrement) and nothing above holds. Slot order.
///
/// Each tier takes what budget the one before left, so a staleness refresher
/// never crowds out a drifted agent, and an arrived agent whose destination
/// then moved is drift-driven and re-acquires promptly.
///
/// Exempt: agents with no destination, and agents whose tick belongs elsewhere —
/// one stepping clear of a pinning mover, and one the ride code moves this
/// tick (riding, boarding, or carried off by a mover; see
/// [`mover_link::takes_tick`]). They follow no path this tick, so a slot spent
/// on them would replan nothing.
///
/// The gate tier's bound: an admitted agent takes the live generation, and an
/// agent not owed takes it every tick, so a newly owed agent can never sort
/// ahead of one already waiting. However often gates flip, an owed agent waits
/// at most ⌈N / budget⌉ admissible ticks, N being the agents owed when it
/// became owed; ticks it spends exempt do not count.
///
/// Reads live components only — no component writes happen here.
fn admit_replans(
    registry: &EntityRegistry,
    snapshot: &[AgentSnapshot],
    nav_graph: Option<&NavGraph>,
    gate: NavGate<'_>,
    collision: &CombinedCollisionWorld<'_>,
    steps: AgentSteps<'_>,
    dt: f32,
) -> ReplanAdmission {
    // Classify each snapshot agent once into a tier, or none. The cooldown is
    // decremented exactly as the apply loop will, so both passes see the same
    // verdict.
    let mut gate_driven: Vec<(u64, bool, u8, EntityId)> = Vec::new();
    let mut drift_driven: Vec<(bool, u8, u32, usize, EntityId)> = Vec::new();
    let mut staleness_only: Vec<(bool, u8, EntityId)> = Vec::new();

    for (index, current) in snapshot.iter().enumerate() {
        let Ok(agent) = registry.get_component::<AgentComponent>(current.id) else {
            continue;
        };
        // An agent that takes no step this tick replans nothing.
        let AgentStep::Ticks(ticks) = steps.step(current.id) else {
            continue;
        };
        let world = mover_link::RideWorld {
            gate,
            collision,
            dt: dt * ticks as f32,
            ticks,
        };
        let Some(destination) = agent.destination else {
            continue;
        };
        if agent.pin_escape.is_some() || mover_link::takes_tick(agent, current.position, world) {
            continue;
        }

        let drifted = agent.planned_destination.is_none_or(|planned| {
            distance_xz(planned, destination) > REPLAN_DEST_THRESHOLD
                || destination_topology_changed(nav_graph, planned, destination)
        }) || blocked_destination_now_directly_routable(
            nav_graph,
            gate,
            agent,
            current.position,
            destination,
        );
        // The apply loop decrements by the step's ticks before the `== 0`
        // test, so a cooldown of at most `ticks` reaches 0 after the decrement
        // and counts as stale.
        let cooldown_elapsed = agent.replan_cooldown_ticks.saturating_sub(ticks) == 0;

        let rank = steps.rank(current.id);
        if gate_change_owes_replan(agent, current.position, nav_graph, gate) {
            gate_driven.push((agent.gate_generation, agent.paced, rank, current.id));
        } else if drifted {
            drift_driven.push((agent.paced, rank, agent.drift_wait_ticks, index, current.id));
        } else if cooldown_elapsed {
            staleness_only.push((agent.paced, rank, current.id));
        }
    }

    let budget = replan_budget(gate_driven.len() + drift_driven.len() + staleness_only.len());
    let slots = budget as usize;
    // Longest owed first; within a generation a leap's spot, then the higher
    // NPC tier; slot order within those (the sort is stable). The tier keys
    // come after the generation, so the ⌈N / budget⌉ bound stands.
    gate_driven.sort_by_key(|&(generation, paced, rank, _)| {
        (generation, std::cmp::Reverse((paced, rank)))
    });
    let mut admitted: Vec<EntityId> = gate_driven
        .into_iter()
        .take(slots)
        .map(|(_, _, _, id)| id)
        .collect();
    // A leap's spot first, then the higher NPC tier, then longest waiting,
    // slot order within a wait (the sort is stable).
    drift_driven.sort_by_key(|&(paced, rank, wait, _, _)| std::cmp::Reverse((paced, rank, wait)));
    let remaining = slots - admitted.len();
    let mut drift_waiting = vec![false; snapshot.len()];
    for (place, &(_, _, _, index, id)) in drift_driven.iter().enumerate() {
        if place < remaining {
            admitted.push(id);
        } else {
            drift_waiting[index] = true;
        }
    }
    let remaining = slots - admitted.len();
    // A leap's spot, then the higher NPC tier, slot order within.
    staleness_only.sort_by_key(|&(paced, rank, _)| std::cmp::Reverse((paced, rank)));
    admitted.extend(
        staleness_only
            .into_iter()
            .take(remaining)
            .map(|(_, _, id)| id),
    );
    ReplanAdmission {
        admitted,
        drift_waiting,
        budget,
    }
}

/// One tick's replan admission.
struct ReplanAdmission {
    /// The agents that replan this tick, at most `budget`.
    admitted: Vec<EntityId>,
    /// This tick's budget: [`replan_budget`] of the agents owed a replan.
    budget: u32,
    /// Per snapshot index: drift-driven but passed over this tick, so its
    /// `drift_wait_ticks` grows.
    drift_waiting: Vec<bool>,
}

/// Whether a gate change still owes `agent`, standing at `position`, a replan,
/// leaving out agents stepping clear of a mover or riding one. Admission also
/// leaves out boarders and bodies a lift carries off, which this cannot see
/// without the tick's collision; the stress map it serves has no lift an
/// agent can board. For harnesses that measure how long a gate change waits.
#[cfg(any(test, feature = "test-support"))]
pub fn gate_replan_owed(
    agent: &AgentComponent,
    position: Vec3,
    nav_graph: Option<&NavGraph>,
    gate: NavGate<'_>,
) -> bool {
    agent.pin_escape.is_none()
        && agent.ride.is_none()
        && gate_change_owes_replan(agent, position, nav_graph, gate)
}

/// Whether the live gate state owes `agent` a replan it has not had. Either a
/// dock change since it last answered closed a crossing still ahead on its
/// route, or it is latched `blocked` and a change since then could have opened
/// a route: a mover leaving a gate, or docking where a link opens. A change
/// that only closes routes leaves a blocked agent alone, so a cycling lift or
/// door does not rerun a failing search for every blocked agent on each flip.
/// Costs nothing while the generations stand.
fn gate_change_owes_replan(
    agent: &AgentComponent,
    position: Vec3,
    nav_graph: Option<&NavGraph>,
    gate: NavGate<'_>,
) -> bool {
    agent.destination.is_some()
        && ((agent.blocked && agent.gate_generation < gate.opened_generation())
            || (agent.gate_generation != gate.generation()
                && route_ahead_closed(agent, position, nav_graph, gate)))
}

/// Whether a mover's dock closes a gated portal or a link still ahead of the
/// agent on its path.
fn route_ahead_closed(
    agent: &AgentComponent,
    position: Vec3,
    nav_graph: Option<&NavGraph>,
    gate: NavGate<'_>,
) -> bool {
    nav_graph.is_some_and(|graph| {
        gate.closes_route_ahead(
            graph,
            &agent.path_crossings,
            &agent.path,
            agent.waypoint_cursor,
            position,
        )
    })
}

fn destination_topology_changed(
    nav_graph: Option<&NavGraph>,
    planned: Vec3,
    destination: Vec3,
) -> bool {
    let Some(graph) = nav_graph else {
        return false;
    };

    // Resolve through the snapping resolver — the same definition the route
    // query resolves endpoints with — so a target skirting in and out of the eroded wall margin
    // does not flap between "routable" and "off-mesh" and force a replan storm.
    match (
        graph.resolve_region_at(planned),
        graph.resolve_region_at(destination),
    ) {
        (Some(planned_region), Some(destination_region)) => planned_region != destination_region,
        (Some(_), None) | (None, Some(_)) => true,
        (None, None) => false,
    }
}

/// Whether a blocked agent's destination now lies in the region its route would
/// start from. The start resolves as the route query resolves it, ground
/// included: a body on a mover with links searches from the mover, so the floor
/// under it in XZ never counts, or a failing search would read as newly
/// routable every tick and bypass the cooldown.
fn blocked_destination_now_directly_routable(
    nav_graph: Option<&NavGraph>,
    gate: NavGate<'_>,
    agent: &AgentComponent,
    position: Vec3,
    destination: Vec3,
) -> bool {
    // `!agent.path.is_empty()` is now unreachable under the `blocked ⇒
    // !has_path` invariant when `agent.blocked` holds; kept as defense-in-depth.
    if !agent.blocked || !agent.path.is_empty() {
        return false;
    }

    let Some(graph) = nav_graph else {
        return false;
    };

    let from = NavStart {
        position,
        ground: agent.ground,
        height: agent.height,
    };
    match (
        from.region(graph, gate),
        graph.resolve_region_at(destination),
    ) {
        (Some(position_region), Some(destination_region)) => position_region == destination_region,
        _ => false,
    }
}

/// Goal path-following speed for the current waypoint, advancing the cursor as
/// the agent reaches each waypoint within `arrival_radius` (XZ). Sets `arrived`
/// when the final waypoint is reached. Returns a scalar speed only; heading is
/// integrated separately so turn-rate limiting acts on persisted state.
fn goal_speed(
    agent: &mut AgentComponent,
    position: Vec3,
    arrival_radius: f32,
    slowdown_radius: f32,
    dt: f32,
) -> f32 {
    if agent.path.is_empty() {
        return 0.0;
    }

    // Advance the cursor past every waypoint already reached, so an agent that
    // overshoots several close waypoints in one tick does not backtrack. Stops at
    // the last waypoint. A plain waypoint counts as reached inside the ordinary
    // arrival radius; a mandatory clearance vertex counts as reached once the
    // agent has effectively CLEARED it — see [`mandatory_waypoint_cleared`] — so a
    // live chase heading is not held hostage to landing the sub-skin band exactly.
    while agent.waypoint_cursor + 1 < agent.path.len() {
        let target = agent.path[agent.waypoint_cursor];
        let mandatory = agent
            .mandatory_waypoints
            .get(agent.waypoint_cursor)
            .copied()
            .unwrap_or(false);
        let reached = if mandatory {
            mandatory_waypoint_cleared(
                position,
                target,
                agent.path[agent.waypoint_cursor + 1],
                arrival_radius,
            )
        } else {
            distance_xz(position, target) <= arrival_radius
        };
        if reached {
            if mandatory && distance_xz(position, target) <= MANDATORY_WAYPOINT_ARRIVAL_RADIUS {
                // Advancing AT the vertex (tight band): a mandatory waypoint is a
                // hard clearance vertex, not just a position target. Carrying the
                // incoming smoothed heading into its next leg rounds the corner
                // back through the endpoint clearance disk. Restart steering so the
                // outgoing safe chord establishes its own heading on this tick.
                //
                // Advancing via the plane-pass clause instead means the agent is
                // already PAST the vertex moving toward the next waypoint, so its
                // heading is already outgoing — keep it. Zeroing there would also
                // erase the momentum the tangent-recovery bias rides on when a
                // recovery replan lands a fresh funnel path mid-window.
                agent.steer_velocity = Vec3::ZERO;
            }
            agent.waypoint_cursor += 1;
        } else {
            break;
        }
    }

    let target = agent.path[agent.waypoint_cursor.min(agent.path.len() - 1)];
    let is_final = agent.waypoint_cursor + 1 >= agent.path.len();
    let final_distance = distance_xz(position, target);
    let pace = paced_speed(agent, position, dt);
    // Intermediate mandatory clearance vertices are traversed at full
    // steered speed: they are corner-offset waypoints a chasing agent must round,
    // not points it must settle onto. The cursor advances via
    // [`mandatory_waypoint_cleared`] as soon as the agent is within the ordinary
    // arrival band AND has passed the vertex plane toward the next leg, so
    // landing the tight sub-skin band exactly is not required and there is
    // nothing to "ease onto" — an intermediate throttle only makes the agent
    // crawl the corner. Arrival deceleration below is reserved for the FINAL
    // destination. `mandatory && !is_final` therefore falls through to full
    // speed. (The stuck-suppression gate in `update_stuck_ticks` still treats
    // this window defensively: a fast turn can show legitimately small forward
    // progress while the heading swings, so suppression there stays correct.)
    if !is_final {
        agent.leash_settled = false;
    } else if let Some(pace) = pace {
        // A paced agent arrives on its destination itself, never a band
        // short of it: its pace already brings its last step onto the
        // destination by the deadline, and it eases by that pace alone, so
        // band arrival or easing here would land it early and short.
        if final_distance <= PACED_ARRIVAL_TOLERANCE {
            agent.arrived = true;
            return 0.0;
        }
        agent.arrived = false;
        return pace;
    } else {
        // A leash holds the arrival until the agent also stands within it:
        // inside the band it presses on toward the destination, which lies
        // within the leash, at no less than the press floor.
        //
        // Once a leashed arrival has held, the leash lets go only an arrival
        // band beyond its radius, so a neighbour's shove does not flip it
        // back to moving (see [`leash_holds`]).
        let held_by_leash = leash_holds(agent, position, target, arrival_radius);
        if final_distance <= arrival_radius && !held_by_leash {
            agent.arrived = true;
            agent.leash_settled = agent.arrival_leash.is_some();
            return 0.0;
        }
        agent.arrived = false;
        agent.leash_settled = false;
        if final_distance < slowdown_radius {
            let eased = agent.steered_speed() * (final_distance / slowdown_radius).clamp(0.0, 1.0);
            if held_by_leash {
                return eased.max(LEASH_PRESS_SPEED_FRACTION * agent.steered_speed());
            }
            return eased;
        }
    }
    pace.unwrap_or_else(|| agent.steered_speed())
}

/// Whether `agent`'s [`ArrivalLeash`] holds it short of arriving at the final
/// waypoint `target` from `position`: it stands beyond the leash, and the
/// waypoint lies within it.
///
/// Settled ([`AgentComponent::leash_settled`]), the agent may stand up to an
/// arrival band beyond the radius before the leash holds it again.
///
/// A final waypoint outside the leash cannot satisfy it, so the arrival band
/// alone decides: a route the planner snapped off the requested point, or a
/// stale route still planned for where a moving slot stood. A stale route is
/// replanned once the destination drifts (half a metre) or its plan goes
/// stale (half a second), and the leash holds again on the new route.
///
/// A leash waived for this destination ([`AgentComponent::leash_waived_at`])
/// never holds.
fn leash_holds(agent: &AgentComponent, position: Vec3, target: Vec3, arrival_radius: f32) -> bool {
    if agent.leash_waived_at.is_some() {
        return false;
    }
    agent.arrival_leash.is_some_and(|leash| {
        let slack = if agent.leash_settled {
            arrival_radius
        } else {
            LEASH_TOLERANCE
        };
        distance_xz(position, leash.anchor) > leash.radius + slack
            && distance_xz(target, leash.anchor) <= leash.radius + LEASH_TOLERANCE
    })
}

/// Whether `agent` stands inside its final arrival band with its leash
/// holding it short: the press [`goal_speed`] floors at
/// [`LEASH_PRESS_SPEED_FRACTION`].
fn held_short_by_leash(agent: &AgentComponent, position: Vec3, arrival_radius: f32) -> bool {
    let Some(&target) = agent.path.last() else {
        return false;
    };
    agent.waypoint_cursor + 1 >= agent.path.len()
        && agent.arrive_in_s.is_none()
        && distance_xz(position, target) <= arrival_radius
        && leash_holds(agent, position, target, arrival_radius)
}

/// A paced agent's speed: the path it has left over the whole steps left
/// before its deadline ([`AgentComponent::arrive_in_s`]), `dt` being one
/// step (one tick for an engaged agent), so its last step lands on the
/// destination, never above the steered speed. Recomputed every step from
/// where the agent stands, so a step it lost to a wall or a turn is made up
/// after. At or past the deadline it has one step left. `None` without a
/// deadline.
fn paced_speed(agent: &AgentComponent, position: Vec3, dt: f32) -> Option<f32> {
    let seconds = agent.arrive_in_s?;
    if dt <= 0.0 {
        return None;
    }
    let ticks_left = (seconds / dt).ceil().max(1.0);
    let cursor = agent.waypoint_cursor.min(agent.path.len().checked_sub(1)?);
    let ahead = agent.path[cursor..]
        .windows(2)
        .map(|leg| distance_xz(leg[0], leg[1]))
        .sum::<f32>();
    let path_left = distance_xz(position, agent.path[cursor]) + ahead;
    Some((path_left / (ticks_left * dt)).min(agent.steered_speed()))
}

/// Integrated pre-collision path-following velocity. Direction comes from the
/// persisted `steer_velocity` heading rotated toward a lookahead/current target;
/// magnitude steps toward `goal_speed` under the acceleration limit.
fn integrated_steer_velocity(
    agent: &AgentComponent,
    position: Vec3,
    goal_speed: f32,
    accel: f32,
    max_turn_rate: f32,
    lookahead_distance: f32,
    dt: f32,
) -> Vec3 {
    if agent.path.is_empty() || agent.arrived || goal_speed <= 0.0 {
        return Vec3::ZERO;
    }

    let Some(target_dir) = target_direction(agent, position, lookahead_distance) else {
        return Vec3::ZERO;
    };
    let heading = rotated_heading(agent.steer_velocity, target_dir, max_turn_rate * dt);
    let current_speed = xz_length(agent.steer_velocity);
    let speed = move_toward(current_speed, goal_speed, accel * dt);
    heading * speed
}

/// XZ direction toward the lookahead point when available, otherwise the
/// current waypoint. `lookahead_distance == 0` disables lookahead.
fn target_direction(
    agent: &AgentComponent,
    position: Vec3,
    lookahead_distance: f32,
) -> Option<Vec3> {
    let target = target_point(agent, position, lookahead_distance)?;
    let to_target = Vec3::new(target.x - position.x, 0.0, target.z - position.z);
    if to_target.length_squared() <= MIN_XZ_LEN_SQ {
        None
    } else {
        Some(to_target.normalize())
    }
}

fn target_point(agent: &AgentComponent, position: Vec3, lookahead_distance: f32) -> Option<Vec3> {
    if agent.path.is_empty() {
        return None;
    }

    let cursor = agent.waypoint_cursor.min(agent.path.len() - 1);
    let current = agent.path[cursor];
    if lookahead_distance <= 0.0 {
        return Some(current);
    }

    let mut remaining = lookahead_distance;
    let mut from = Vec3::new(position.x, 0.0, position.z);
    for (offset, waypoint) in agent.path[cursor..].iter().enumerate() {
        let to = Vec3::new(waypoint.x, 0.0, waypoint.z);
        let segment = to - from;
        let len = segment.length();
        if len <= 1e-6 {
            from = to;
            continue;
        }
        if remaining <= len {
            let point = from + segment * (remaining / len);
            return Some(Vec3::new(point.x, waypoint.y, point.z));
        }
        if agent
            .mandatory_waypoints
            .get(cursor + offset)
            .copied()
            .unwrap_or(false)
        {
            return Some(*waypoint);
        }
        remaining -= len;
        from = to;
    }

    // The requested lookahead lies beyond the remaining corridor; fall back to
    // the current waypoint instead of aiming off-path.
    Some(current)
}

fn rotated_heading(current_velocity: Vec3, target_dir: Vec3, max_delta: f32) -> Vec3 {
    let current_len_sq =
        current_velocity.x * current_velocity.x + current_velocity.z * current_velocity.z;
    if current_len_sq <= MIN_XZ_LEN_SQ {
        return Vec3::new(target_dir.x, 0.0, target_dir.z).normalize();
    }

    let current = Vec3::new(current_velocity.x, 0.0, current_velocity.z).normalize();
    let target = Vec3::new(target_dir.x, 0.0, target_dir.z).normalize();
    let dot = current.dot(target).clamp(-1.0, 1.0);
    let cross_y = current.x * target.z - current.z * target.x;
    let angle = cross_y.atan2(dot);
    let step = angle.clamp(-max_delta, max_delta);
    let (sin, cos) = step.sin_cos();
    Vec3::new(
        current.x * cos - current.z * sin,
        0.0,
        current.x * sin + current.z * cos,
    )
    .normalize()
}

fn move_toward(current: f32, target: f32, max_step: f32) -> f32 {
    let delta = target - current;
    if delta.abs() <= max_step {
        target
    } else {
        current + delta.signum() * max_step
    }
}

fn clamp_xz_speed(mut velocity: Vec3, max_speed: f32) -> Vec3 {
    let speed = xz_length(velocity);
    if speed > max_speed && speed > 1e-6 {
        let scale = max_speed / speed;
        velocity.x *= scale;
        velocity.z *= scale;
    }
    velocity
}

fn recovery_tangent_bias(steer_velocity: Vec3, steered_speed: f32) -> Vec3 {
    let tangent = Vec3::new(-steer_velocity.z, 0.0, steer_velocity.x);
    if tangent.length_squared() <= MIN_XZ_LEN_SQ {
        Vec3::ZERO
    } else {
        tangent.normalize() * (TANGENT_BIAS * steered_speed)
    }
}

/// True when the agent has effectively cleared a mandatory, non-final clearance
/// vertex and the cursor may advance past it. Either:
///   - it is within the tight collision-scale band (`MANDATORY_WAYPOINT_ARRIVAL_RADIUS`),
///     essentially on the vertex; OR
///   - it is within the ordinary arrival band of the vertex AND has passed the
///     vertex plane toward the next waypoint (`(position - vertex) · (next - vertex) >= 0`).
///
/// The second clause lets a chasing agent round the corner smoothly without
/// landing the sub-skin band exactly, while the plane running through the vertex
/// keeps it from cutting back inside the corner clearance disk. A degenerate
/// outgoing leg (next == vertex in XZ) falls back to the tight band alone.
fn mandatory_waypoint_cleared(
    position: Vec3,
    vertex: Vec3,
    next: Vec3,
    arrival_radius: f32,
) -> bool {
    let to_vertex = distance_xz(position, vertex);
    if to_vertex <= MANDATORY_WAYPOINT_ARRIVAL_RADIUS {
        return true;
    }
    if to_vertex > arrival_radius {
        return false;
    }
    let outgoing = Vec3::new(next.x - vertex.x, 0.0, next.z - vertex.z);
    if outgoing.length_squared() <= MIN_XZ_LEN_SQ {
        return false;
    }
    let past = Vec3::new(position.x - vertex.x, 0.0, position.z - vertex.z);
    past.dot(outgoing) >= 0.0
}

/// True when the agent's current path target is a mandatory clearance vertex it
/// is inside the arrival band of: mandatory, non-final, and within the ordinary
/// arrival band (`arrival_radius`). Intermediate mandatory vertices are traversed
/// at full steered speed, but this window still sees legitimately-small forward
/// progress on a tick or two — the tight-band heading restart in [`goal_speed`]
/// zeroes and re-accelerates the speed, and a hard full-speed corner turn
/// advances mostly sideways — so [`update_stuck_ticks`] uses it to preserve the
/// dedicated absolute easing floor instead of the ordinary intent-relative one.
fn easing_onto_mandatory_waypoint(
    agent: &AgentComponent,
    position: Vec3,
    arrival_radius: f32,
) -> bool {
    if agent.path.is_empty() {
        return false;
    }
    let cursor = agent.waypoint_cursor.min(agent.path.len() - 1);
    let is_final = agent.waypoint_cursor + 1 >= agent.path.len();
    let mandatory = agent
        .mandatory_waypoints
        .get(cursor)
        .copied()
        .unwrap_or(false);
    mandatory && !is_final && distance_xz(position, agent.path[cursor]) < arrival_radius
}

#[allow(clippy::too_many_arguments)]
fn update_stuck_ticks(
    agent: &mut AgentComponent,
    start_position: Vec3,
    resolved_position: Vec3,
    steer_velocity: Vec3,
    expected_goal_progress: f32,
    has_recovery_intent: bool,
    easing_onto_mandatory: bool,
    // Ticks this step spans: a wedge counts every one, so recovery fires on
    // the first step at or past the threshold.
    ticks: u32,
) {
    if !has_recovery_intent {
        agent.stuck_ticks = 0;
        return;
    }

    let goal_dir = Vec3::new(steer_velocity.x, 0.0, steer_velocity.z).normalize();
    let displacement = Vec3::new(
        resolved_position.x - start_position.x,
        0.0,
        resolved_position.z - start_position.z,
    );
    let progress = displacement.dot(goal_dir);
    // Inside a mandatory clearance vertex's arrival band the agent runs at full
    // steered speed, but goal-projected forward progress can briefly be tiny yet
    // positive — the tight-band heading restart re-accelerates from zero and a
    // hard corner turn advances mostly sideways. Measure it against the much
    // smaller easing floor instead of the ordinary intent-relative floor: bounded
    // suppression that never trips on a real corner turn yet still accumulates — and eventually
    // escalates to tangent recovery — against a genuine no-progress wedge.
    let floor = if easing_onto_mandatory {
        MANDATORY_EASING_PROGRESS_EPSILON
    } else {
        expected_goal_progress * STUCK_PROGRESS_INTENT_FRACTION
    };
    if progress < floor {
        agent.stuck_ticks = agent.stuck_ticks.saturating_add(ticks);
    } else {
        agent.stuck_ticks = 0;
    }
}

/// Whether an agent at `position` stands about as near `destination` as body
/// spacing lets it: a player's distance covers the spot, and the agent has
/// reached that distance on the spot's own side of the player.
fn as_near_as_players_allow(
    size: BodySize,
    position: Vec3,
    destination: Vec3,
    arrival_radius: f32,
    near_players: &NearBodies,
) -> bool {
    near_players.as_slice().iter().any(|near| {
        let player = near.body.centre;
        let distance = min_body_distance(size, near.body.size);
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let out = flat(destination - player);
        let nearest = player
            + out
                .try_normalize()
                .unwrap_or_else(|| flat(position - player).normalize_or_zero())
                * distance;
        out.length() < distance && distance_xz(position, nearest) <= arrival_radius
    })
}

fn has_stuck_recovery_intent(
    agent: &AgentComponent,
    goal_speed: f32,
    steer_velocity: Vec3,
) -> bool {
    !agent.path.is_empty()
        && !agent.blocked
        && goal_speed > STUCK_INTENT_SPEED_EPSILON
        && steer_velocity.length_squared() > MIN_XZ_LEN_SQ
}

fn xz_length(velocity: Vec3) -> f32 {
    (velocity.x * velocity.x + velocity.z * velocity.z).sqrt()
}

/// Order-independent separation steering: an O(n) scan (per agent) over the
/// frozen snapshot summing a push away from each neighbor whose capsule overlaps
/// `self` (center distance < radius sum) or sits within the comfort band
/// (`SEPARATION_RADIUS_FACTOR * radius`). Pushes are weighted by how deep the
/// overlap is (closer neighbors push harder) and clamped to a fraction of the
/// agent's top speed. Self is skipped, and so is a neighbor wholly above or below.
/// XZ only — agents do not push each other vertically.
fn separation(current: &AgentSnapshot, agent: &AgentComponent, snapshot: &[AgentSnapshot]) -> Vec3 {
    let comfort = SEPARATION_RADIUS_FACTOR * agent.radius;
    let mut push = Vec3::ZERO;

    for other in snapshot {
        let above = (current.position.y - other.position.y).abs();
        if other.id == current.id || above >= current.half_extent + other.half_extent {
            continue;
        }
        let offset = Vec3::new(
            current.position.x - other.position.x,
            0.0,
            current.position.z - other.position.z,
        );
        let dist = offset.length();
        // The trigger distance: capsules touching, or within the comfort band,
        // whichever is larger.
        let trigger = (agent.radius + other.radius).max(comfort);
        if dist >= trigger {
            continue;
        }

        let dir = if dist > 1e-6 {
            offset / dist
        } else {
            // Exactly coincident: pick a deterministic lateral direction so two
            // perfectly-stacked agents still separate (entity-id breaks the tie).
            if current.id.to_raw() < other.id.to_raw() {
                Vec3::X
            } else {
                Vec3::NEG_X
            }
        };
        // Weight: 1 at full overlap, → 0 at the trigger edge. Closer pushes
        // harder, so deep overlaps resolve first.
        let weight = 1.0 - (dist / trigger);
        push += dir * weight;
    }

    if push.length_squared() <= 1e-12 {
        return Vec3::ZERO;
    }
    push.normalize() * (shove_speed(agent) * SEPARATION_STRENGTH)
}

/// The speed crowding and stuck recovery push an agent at: its steered speed,
/// or its base speed bound for a leap's spot, deadline or not, whose steered
/// speed is only a cap that may be many times its stride.
fn shove_speed(agent: &AgentComponent) -> f32 {
    if agent.paced {
        agent.move_speed
    } else {
        agent.steered_speed()
    }
}

fn separation_preserving_goal_progress(steer_velocity: Vec3, separation: Vec3) -> Vec3 {
    if steer_velocity.length_squared() <= MIN_XZ_LEN_SQ
        || separation.length_squared() <= MIN_XZ_LEN_SQ
    {
        return separation;
    }

    let goal_dir = Vec3::new(steer_velocity.x, 0.0, steer_velocity.z).normalize();
    let backward = separation.dot(goal_dir);
    if backward < 0.0 {
        separation - goal_dir * backward
    } else {
        separation
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod blocking_volume_route_tests;
#[cfg(test)]
mod blocking_volume_tests;
#[cfg(test)]
mod dormant_step_tests;
#[cfg(test)]
mod environment_tests;
#[cfg(test)]
mod gate_tests;
#[cfg(test)]
mod mover_alloc_tests;
#[cfg(test)]
mod mover_contact_tests;
#[cfg(test)]
mod mover_link_tests;

#[cfg(test)]
mod held_world_participation {
    use super::*;
    use crate::collision::CollisionWorld;
    use postretro_entities::Transform;
    use postretro_entities::components::inventory::Inventory;

    #[test]
    fn held_world_participation_omits_neighbor_separation_and_resumes_movement() {
        fn scenario(held_neighbor: bool) -> (Vec3, Vec3, Vec3) {
            let mut registry = EntityRegistry::new();
            let holder = registry.spawn(Transform::default());
            let walker = registry.spawn(Transform::default());
            let neighbor = registry.spawn(Transform {
                position: Vec3::Z * 0.2,
                ..Transform::default()
            });
            let mut agent = AgentComponent::new(0.35, 1.8, 0.4, 3.5);
            agent.destination = Some(Vec3::X * 10.0);
            agent.planned_destination = agent.destination;
            agent.path = vec![Vec3::X * 10.0];
            agent.replan_cooldown_ticks = u32::MAX;
            registry.set_component(walker, agent.clone()).unwrap();
            if held_neighbor {
                registry.set_component(neighbor, agent.clone()).unwrap();
                let mut inventory = Inventory::default();
                inventory.wieldables[9] = Some(neighbor);
                registry.set_component(holder, inventory).unwrap();
            }
            let before = registry
                .get_component::<Transform>(neighbor)
                .unwrap()
                .position;
            tick(
                &mut registry,
                &CollisionWorld::new(),
                None,
                postretro_collision::EnvironmentView::level_only(0.0),
                1.0 / 60.0,
            );
            let walker_position = registry
                .get_component::<Transform>(walker)
                .unwrap()
                .position;
            assert_eq!(
                registry
                    .get_component::<Transform>(neighbor)
                    .unwrap()
                    .position,
                before
            );
            if held_neighbor {
                assert_eq!(
                    registry.get_component::<AgentComponent>(neighbor).unwrap(),
                    &agent
                );
                registry
                    .set_component(holder, Inventory::default())
                    .unwrap();
                tick(
                    &mut registry,
                    &CollisionWorld::new(),
                    None,
                    postretro_collision::EnvironmentView::level_only(0.0),
                    1.0 / 60.0,
                );
            }
            (
                walker_position,
                before,
                registry
                    .get_component::<Transform>(neighbor)
                    .unwrap()
                    .position,
            )
        }
        let held = scenario(true);
        let absent = scenario(false);
        assert_eq!(
            held.0, absent.0,
            "a held neighbor exerts no separation force"
        );
        assert!(held.0.x > 0.0, "the world agent still follows its path");
        assert_ne!(
            held.1, held.2,
            "release resumes the retained navigation path"
        );
    }
}
