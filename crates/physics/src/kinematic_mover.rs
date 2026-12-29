//! Fixed-tick deterministic kinematic mover driver.
//!
//! The driver is intentionally a pure function of component phase, static path
//! data, and fixed `dt`. It reads no clock, RNG, host role, or external state.

use std::collections::HashMap;

use crate::collision::moving::{MoverPose, MoverPoseSource, MoverTranslationLeg};
use glam::{Quat, Vec3};
use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, KinematicMoverComponent,
    KinematicMoverMode, Transform,
};
use postretro_level_format::kinematic_geometry::KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH;

mod auto_close;
mod blocking;
mod command;
mod dock;
mod forced_phase;
mod path_fraction;
mod pin;
mod pin_escape;
#[cfg(test)]
mod pin_test_fixtures;
#[cfg(test)]
mod pin_tests;
#[cfg(test)]
mod pin_volume_tests;

pub use auto_close::MoverAutoCloseTimers;
pub use blocking::{
    AgentMoverPair, MoverBlockingState, MoverEventKind, RIDER_GRACE_MS, run_mover_blocking_pass,
};
pub use command::apply_mover_command;
pub use dock::{MoverDockTable, mover_docked_waypoint, mover_moves_on_its_own};
pub use forced_phase::{ForcedPhaseError, set_mover_phase_at_path_fraction};
pub use path_fraction::{MoverPathArcLengths, PathPoint, mover_path_fraction};
pub use pin::{npc_body_kind, run_mover_pin_pretest};
pub use pin_escape::find_mover_clear_point;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoverTickState {
    pub entity: EntityId,
    pub transform: Transform,
    pub linear_velocity: Vec3,
    pub tick_delta: Vec3,
    pub angular_velocity: Vec3,
    pub tick_rotation_delta: Quat,
    pub carry_yaw: bool,
    pub tick_dt: f32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct MoverEndpointArrivals {
    opened: bool,
    closed: bool,
}

#[derive(Debug, Default, Clone)]
pub struct MoverTickStateTable {
    states: HashMap<u32, MoverTickState>,
    translation_legs: HashMap<u32, Vec<MoverTranslationLeg>>,
    endpoint_arrivals: Vec<(u32, MoverEndpointArrivals)>,
    blocking_state: MoverBlockingState,
    mover_entities: Vec<EntityId>,
    docks: MoverDockTable,
}

impl MoverTickStateTable {
    pub fn clear(&mut self) {
        self.states.clear();
        self.translation_legs.clear();
        self.endpoint_arrivals.clear();
        self.blocking_state.clear();
        self.mover_entities.clear();
        self.docks.clear();
    }

    /// Dock state of the movers navigation records name.
    pub fn docks(&self) -> &MoverDockTable {
        &self.docks
    }

    /// Track the docks of every mover a navigation record names from the next
    /// mover tick on: `gated` and `linked` are the (mover id, waypoint) docks
    /// that close a portal and that open a link. See [`MoverDockTable`].
    pub fn watch_mover_docks(&mut self, gated: &[(u32, u32)], linked: &[(u32, u32)]) {
        self.docks.watch(gated, linked);
    }

    fn begin_tick(&mut self) {
        self.states.clear();
        self.translation_legs.clear();
        self.endpoint_arrivals.clear();
        self.mover_entities.clear();
        self.docks.begin_tick();
    }

    pub fn publish(&mut self, mover_id: u32, state: MoverTickState) {
        self.states.insert(mover_id, state);
    }

    /// Every published mover's state for this tick, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = (u32, &MoverTickState)> + '_ {
        self.states
            .iter()
            .map(|(mover_id, state)| (*mover_id, state))
    }

    pub fn get(&self, mover_id: u32) -> Option<&MoverTickState> {
        self.states.get(&mover_id)
    }

    pub fn terminus_events(&self) -> impl Iterator<Item = (MoverEventKind, u32)> + '_ {
        self.endpoint_arrivals
            .iter()
            .flat_map(|(mover_id, arrivals)| {
                [
                    arrivals
                        .opened
                        .then_some((MoverEventKind::Opened, *mover_id)),
                    arrivals
                        .closed
                        .then_some((MoverEventKind::Closed, *mover_id)),
                ]
                .into_iter()
                .flatten()
            })
    }

    /// See [`MoverBlockingState::agent_yields`].
    pub fn agent_yields(&self) -> &[AgentMoverPair] {
        self.blocking_state.agent_yields()
    }

    /// See [`MoverBlockingState::yield_agent_as_corpse`].
    pub fn yield_agent_as_corpse(&mut self, agent: EntityId, mover_id: u32) {
        self.blocking_state.yield_agent_as_corpse(agent, mover_id);
    }

    /// See [`MoverBlockingState::agent_yields_as_corpse`].
    pub fn agent_yields_as_corpse(&self, agent: EntityId, mover_id: u32) -> bool {
        self.blocking_state.agent_yields_as_corpse(agent, mover_id)
    }

    /// Split the tick-local pose view from the host-only policy timers. The
    /// collision pass needs both after motion is published. Per-tick reset is
    /// separate from `clear()`, which is the full level-lifetime reset.
    pub fn split_for_blocking(&mut self) -> (MoverTickPoseSource<'_>, &mut MoverBlockingState) {
        (
            MoverTickPoseSource {
                states: &self.states,
                translation_legs: &self.translation_legs,
                endpoint_arrivals: &self.endpoint_arrivals,
            },
            &mut self.blocking_state,
        )
    }
}

pub struct MoverTickPoseSource<'a> {
    states: &'a HashMap<u32, MoverTickState>,
    translation_legs: &'a HashMap<u32, Vec<MoverTranslationLeg>>,
    endpoint_arrivals: &'a [(u32, MoverEndpointArrivals)],
}

impl MoverPoseSource for MoverTickPoseSource<'_> {
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        self.states.get(&mover_id).map(|state| MoverPose {
            transform: state.transform,
            linear_velocity: state.linear_velocity,
            tick_delta: state.tick_delta,
            angular_velocity: state.angular_velocity,
            tick_rotation_delta: state.tick_rotation_delta,
            carry_yaw: state.carry_yaw,
            tick_dt: state.tick_dt,
        })
    }

    fn translation_legs(&self, mover_id: u32) -> Option<&[MoverTranslationLeg]> {
        self.translation_legs.get(&mover_id).map(Vec::as_slice)
    }

    fn had_endpoint_arrival(&self, mover_id: u32) -> bool {
        self.endpoint_arrivals.iter().any(|(id, _)| *id == mover_id)
    }
}

impl MoverPoseSource for MoverTickStateTable {
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        self.get(mover_id).map(|state| MoverPose {
            transform: state.transform,
            linear_velocity: state.linear_velocity,
            tick_delta: state.tick_delta,
            angular_velocity: state.angular_velocity,
            tick_rotation_delta: state.tick_rotation_delta,
            carry_yaw: state.carry_yaw,
            tick_dt: state.tick_dt,
        })
    }

    fn translation_legs(&self, mover_id: u32) -> Option<&[MoverTranslationLeg]> {
        self.translation_legs.get(&mover_id).map(Vec::as_slice)
    }

    fn had_endpoint_arrival(&self, mover_id: u32) -> bool {
        self.endpoint_arrivals.iter().any(|(id, _)| *id == mover_id)
    }
}

/// The world-up twist of `rotation`, in radians wrapped to [-π, π): the yaw a
/// rider's facing or view carries from a mover, which never takes its pitch or
/// roll (`movement.md` §6). Zero for a non-finite, degenerate or pure
/// pitch/roll rotation.
pub fn world_up_yaw(rotation: Quat) -> f32 {
    if !rotation.is_finite() || rotation.length_squared() <= 1.0e-12 {
        return 0.0;
    }
    let rotation = rotation.normalize();
    let twist_length = (rotation.w * rotation.w + rotation.y * rotation.y).sqrt();
    if twist_length <= 1.0e-6 {
        return 0.0;
    }
    let yaw = 2.0 * (rotation.y / twist_length).atan2(rotation.w / twist_length);
    (yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// Run every active `KinematicMover` component once and republish the live
/// side-table. Callers wire this after `snapshot_transforms` and before any
/// collision consumer for the tick.
pub fn run_kinematic_mover_tick(
    registry: &mut EntityRegistry,
    side_table: &mut MoverTickStateTable,
    tick_dt: f32,
) {
    run_kinematic_mover_tick_holding(registry, side_table, tick_dt, &[]);
}

/// [`run_kinematic_mover_tick`], except that movers in `held` stand still this
/// tick: phase and transform unchanged, pose published at rest.
pub fn run_kinematic_mover_tick_holding(
    registry: &mut EntityRegistry,
    side_table: &mut MoverTickStateTable,
    tick_dt: f32,
    held: &[EntityId],
) {
    side_table.begin_tick();
    side_table.mover_entities.extend(
        registry
            .iter_with_kind(ComponentKind::KinematicMover)
            .map(|(id, _)| id),
    );

    for index in 0..side_table.mover_entities.len() {
        let entity = side_table.mover_entities[index];
        let Ok(mut transform) = registry.get_component::<Transform>(entity).copied() else {
            continue;
        };
        let (mover_id, carry_yaw, pose, endpoint_arrivals, translation_legs) = {
            let Ok(ComponentValue::KinematicMover(mover)) =
                registry.get_component_value_mut(entity, ComponentKind::KinematicMover)
            else {
                continue;
            };
            let (pose, endpoint_arrivals, translation_legs) = if held.contains(&entity) {
                let pose = MoverPose {
                    transform,
                    ..mover_pose_for_current_phase(transform, mover, tick_dt)
                };
                (pose.at_rest(), MoverEndpointArrivals::default(), Vec::new())
            } else {
                advance_mover_phase_one_tick_with_arrivals(mover, &mut transform, tick_dt)
            };
            side_table.docks.update(mover);
            (
                mover.mover_id,
                mover.carry_yaw,
                pose,
                endpoint_arrivals,
                translation_legs,
            )
        };

        let _ = registry.set_component(entity, transform);
        side_table.publish(
            mover_id,
            MoverTickState {
                entity,
                transform,
                linear_velocity: pose.linear_velocity,
                tick_delta: pose.tick_delta,
                angular_velocity: pose.angular_velocity,
                tick_rotation_delta: pose.tick_rotation_delta,
                carry_yaw,
                tick_dt: pose.tick_dt,
            },
        );
        if !translation_legs.is_empty() {
            side_table
                .translation_legs
                .insert(mover_id, translation_legs);
        }
        if endpoint_arrivals != MoverEndpointArrivals::default() {
            side_table
                .endpoint_arrivals
                .push((mover_id, endpoint_arrivals));
        }
    }
    side_table.docks.undock_unseen();
}

pub fn mover_pose_for_current_phase(
    transform: Transform,
    mover: &KinematicMoverComponent,
    tick_dt: f32,
) -> MoverPose {
    let mut transform = transform;
    transform.position = position_for_phase(mover);
    if mover.spin_angle_rad != 0.0
        || mover.spin_rate_rad_s != 0.0
        || mover.spin_target_rate_rad_s != 0.0
    {
        transform.rotation = Quat::from_axis_angle(mover.spin_axis, mover.spin_angle_rad);
    }
    let linear_velocity = mover.current_linear_velocity;
    let (angular_velocity, tick_rotation_delta) = angular_kinematics_for_current_phase(mover);
    MoverPose {
        transform,
        linear_velocity,
        tick_delta: if tick_dt.is_finite() && tick_dt > 0.0 {
            linear_velocity * tick_dt
        } else {
            Vec3::ZERO
        },
        angular_velocity,
        tick_rotation_delta,
        carry_yaw: mover.carry_yaw,
        tick_dt,
    }
}

/// Preview the next shared-driver pose without mutating replicated phase. Stop
/// holds clear `blocked` only in the clone so host policy can ask whether the
/// same leading sweep remains obstructed before allowing motion to resume.
fn preview_next_mover_pose(
    mover: &KinematicMoverComponent,
    transform: Transform,
    tick_dt: f32,
    ignore_stop_hold: bool,
) -> MoverPose {
    let mut preview_mover = mover.clone();
    if ignore_stop_hold {
        preview_mover.blocked = false;
    }
    let mut preview_transform = transform;
    advance_mover_phase_one_tick(&mut preview_mover, &mut preview_transform, tick_dt)
}

fn mover_is_at_open_terminus(mover: &KinematicMoverComponent) -> bool {
    mover.waypoints.len() >= 2
        && usize::from(mover.segment_index) == mover.waypoints.len() - 1
        && mover.segment_elapsed_ms <= f32::EPSILON
}

fn mover_is_at_closed_terminus(mover: &KinematicMoverComponent) -> bool {
    mover.waypoints.len() >= 2
        && mover.segment_index == 0
        && mover.segment_elapsed_ms <= f32::EPSILON
}

/// A mover closes a camera portal only while fully settled at waypoint zero.
///
/// `was_active_this_tick` is the settle-tick gate: an arrival can already have
/// the closed pose, but the renderer may still blend from the preceding open
/// pose. Waiting until the following inactive tick keeps camera culling
/// conservative. This deliberately does not inspect `started`, because a
/// freshly spawned `start_on_spawn` mover is still physically closed before its
/// first simulation tick.
pub fn mover_is_docked_closed(mover: &KinematicMoverComponent) -> bool {
    mover_is_at_closed_terminus(mover)
        && mover.current_linear_velocity.length_squared() <= f32::EPSILON * f32::EPSILON
        && !mover.was_active_this_tick
        && !mover.blocked
}

pub fn advance_mover_phase_one_tick(
    mover: &mut KinematicMoverComponent,
    transform: &mut Transform,
    tick_dt: f32,
) -> MoverPose {
    advance_mover_phase_one_tick_with_arrivals(mover, transform, tick_dt).0
}

/// [`advance_mover_phase_one_tick`] for hot loops: the tick's translation legs
/// land in the caller's scratch, cleared first, so stepping allocates nothing
/// once the scratch has grown.
pub fn advance_mover_phase_one_tick_reusing_legs(
    mover: &mut KinematicMoverComponent,
    transform: &mut Transform,
    tick_dt: f32,
    translation_legs: &mut Vec<MoverTranslationLeg>,
) -> MoverPose {
    translation_legs.clear();
    advance_mover_phase_one_tick_into(mover, transform, tick_dt, translation_legs).0
}

fn advance_mover_phase_one_tick_with_arrivals(
    mover: &mut KinematicMoverComponent,
    transform: &mut Transform,
    tick_dt: f32,
) -> (MoverPose, MoverEndpointArrivals, Vec<MoverTranslationLeg>) {
    let mut translation_legs = Vec::new();
    let (pose, endpoint_arrivals) =
        advance_mover_phase_one_tick_into(mover, transform, tick_dt, &mut translation_legs);
    (pose, endpoint_arrivals, translation_legs)
}

fn advance_mover_phase_one_tick_into(
    mover: &mut KinematicMoverComponent,
    transform: &mut Transform,
    tick_dt: f32,
    translation_legs: &mut Vec<MoverTranslationLeg>,
) -> (MoverPose, MoverEndpointArrivals) {
    let mut endpoint_arrivals = MoverEndpointArrivals::default();
    // Completion and restart own stale-hold cleanup across every peer. A client
    // only reconciles the host's phase, so it must never retain a completed hold.
    if mover.completed {
        mover.blocked = false;
    }
    if mover.blocked {
        return (
            blocked_mover_pose(mover, transform, tick_dt),
            endpoint_arrivals,
        );
    }
    let (angular_velocity, tick_rotation_delta) = advance_spin_phase(mover, transform, tick_dt);
    let start_position = position_for_phase(mover);
    transform.position = start_position;
    let end_position = advance_mover(mover, tick_dt, &mut endpoint_arrivals, translation_legs);
    transform.position = end_position;
    if mover.completed {
        mover.blocked = false;
    }
    let tick_delta = end_position - start_position;
    let linear_velocity = if tick_dt.is_finite() && tick_dt > 0.0 {
        tick_delta / tick_dt
    } else {
        Vec3::ZERO
    };
    mover.current_linear_velocity = linear_velocity;
    let pose = MoverPose {
        transform: *transform,
        linear_velocity,
        tick_delta,
        angular_velocity,
        tick_rotation_delta,
        carry_yaw: mover.carry_yaw,
        tick_dt,
    };
    (pose, endpoint_arrivals)
}

/// Publish a zero-motion tick while a host-authoritative stop hold is active.
/// The driver still refreshes provenance so carry and replay cannot reuse the
/// prior tick's rotation or velocity.
fn blocked_mover_pose(
    mover: &mut KinematicMoverComponent,
    transform: &mut Transform,
    tick_dt: f32,
) -> MoverPose {
    mover.spin_angle_before_tick_rad = mover.spin_angle_rad;
    mover.was_active_this_tick = false;
    mover.current_linear_velocity = Vec3::ZERO;
    transform.position = position_for_phase(mover);
    if mover.spin_axis != Vec3::ZERO {
        transform.rotation = Quat::from_axis_angle(mover.spin_axis, mover.spin_angle_rad);
    }
    MoverPose {
        transform: *transform,
        linear_velocity: Vec3::ZERO,
        tick_delta: Vec3::ZERO,
        angular_velocity: Vec3::ZERO,
        tick_rotation_delta: Quat::IDENTITY,
        carry_yaw: mover.carry_yaw,
        tick_dt,
    }
}

fn advance_spin_phase(
    mover: &mut KinematicMoverComponent,
    transform: &mut Transform,
    tick_dt: f32,
) -> (Vec3, Quat) {
    mover.spin_angle_before_tick_rad = mover.spin_angle_rad;
    let has_spin_work = mover.spin_rate_rad_s != 0.0 || mover.spin_target_rate_rad_s != 0.0;
    let has_valid_tick = tick_dt.is_finite() && tick_dt > 0.0;
    mover.was_active_this_tick = mover.started && !mover.completed && has_valid_tick;
    if !mover.was_active_this_tick || !has_spin_work {
        return (Vec3::ZERO, Quat::IDENTITY);
    }

    let start_rotation = transform.rotation;
    mover.spin_rate_rad_s = ramp_spin_rate(
        mover.spin_rate_rad_s,
        mover.spin_target_rate_rad_s,
        mover.spin_accel_rad_s2,
        tick_dt,
    );
    let tick_angle_rad = mover.spin_rate_rad_s * tick_dt;
    mover.spin_angle_rad =
        (mover.spin_angle_rad + tick_angle_rad).rem_euclid(std::f32::consts::TAU);
    let end_rotation = Quat::from_axis_angle(mover.spin_axis, mover.spin_angle_rad);
    transform.rotation = end_rotation;
    (
        mover.spin_axis * mover.spin_rate_rad_s,
        end_rotation * start_rotation.inverse(),
    )
}

fn ramp_spin_rate(current_rate: f32, target_rate: f32, accel_rad_s2: f32, tick_dt: f32) -> f32 {
    if accel_rad_s2 == 0.0 {
        return target_rate;
    }

    let max_change = accel_rad_s2 * tick_dt;
    if current_rate < target_rate {
        (current_rate + max_change).min(target_rate)
    } else {
        (current_rate - max_change).max(target_rate)
    }
}

fn angular_kinematics_for_current_phase(mover: &KinematicMoverComponent) -> (Vec3, Quat) {
    if !mover.was_active_this_tick || mover.spin_rate_rad_s == 0.0 {
        return (Vec3::ZERO, Quat::IDENTITY);
    }

    let angular_velocity = mover.spin_axis * mover.spin_rate_rad_s;
    let start_rotation = Quat::from_axis_angle(mover.spin_axis, mover.spin_angle_before_tick_rad);
    let end_rotation = Quat::from_axis_angle(mover.spin_axis, mover.spin_angle_rad);
    let tick_rotation_delta = end_rotation * start_rotation.inverse();
    (angular_velocity, tick_rotation_delta)
}

fn advance_mover(
    mover: &mut KinematicMoverComponent,
    tick_dt: f32,
    endpoint_arrivals: &mut MoverEndpointArrivals,
    translation_legs: &mut Vec<MoverTranslationLeg>,
) -> Vec3 {
    let mut position = position_for_phase(mover);
    let tick_ms = if tick_dt.is_finite() && tick_dt > 0.0 {
        tick_dt * 1000.0
    } else {
        0.0
    };
    let mut remaining_ms = tick_ms;

    if remaining_ms <= 0.0 || !mover.started || mover.completed || !path_can_move(mover) {
        return position;
    }

    while remaining_ms > 0.0 {
        if mover.wait_remaining_ms > 0.0 {
            let consumed = mover.wait_remaining_ms.min(remaining_ms);
            mover.wait_remaining_ms -= consumed;
            remaining_ms -= consumed;
            position = endpoint_position(mover);
            if mover.wait_remaining_ms > 0.0 {
                break;
            }
            if mover.target_segment == Some(mover.segment_index) {
                end_directed_run(mover);
                break;
            }
            if mover.mode == KinematicMoverMode::Once && at_final_endpoint(mover) {
                mover.completed = true;
                break;
            }
            continue;
        }

        let Some((from_index, to_index)) = segment_indices(mover) else {
            if mover.mode == KinematicMoverMode::Once && at_final_endpoint(mover) {
                mover.completed = true;
            }
            position = endpoint_position(mover);
            break;
        };

        let from = mover.waypoints[from_index];
        let to = mover.waypoints[to_index];
        let segment = to - from;
        let length = segment.length();
        if !length.is_finite() || length <= KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH {
            mover.segment_elapsed_ms = 0.0;
            mover.segment_index = to_index as u16;
            position = to;
            mover.completed = true;
            break;
        }

        let duration_ms = (length / mover.speed_mps) * 1000.0;
        let elapsed = mover.segment_elapsed_ms.clamp(0.0, duration_ms);
        let available_ms = (duration_ms - elapsed).max(0.0);
        let leg_start_fraction = tick_fraction(tick_ms, remaining_ms);
        if remaining_ms < available_ms {
            let leg_start = position;
            mover.segment_elapsed_ms = elapsed + remaining_ms;
            let fraction = mover.segment_elapsed_ms / duration_ms;
            position = from.lerp(to, fraction);
            record_translation_leg(
                translation_legs,
                leg_start,
                position,
                leg_start_fraction,
                1.0,
            );
            remaining_ms = 0.0;
        } else {
            let leg_start = position;
            remaining_ms -= available_ms;
            mover.segment_elapsed_ms = 0.0;
            mover.segment_index = to_index as u16;
            position = to;
            record_translation_leg(
                translation_legs,
                leg_start,
                position,
                leg_start_fraction,
                tick_fraction(tick_ms, remaining_ms),
            );
            let last = mover.waypoints.len().saturating_sub(1);
            endpoint_arrivals.opened |= mover.direction_sign > 0 && to_index == last;
            endpoint_arrivals.closed |= mover.direction_sign < 0 && to_index == 0;
            handle_arrival_at_waypoint(mover);
            if mover.completed || !mover.started {
                break;
            }
        }
    }

    position
}

fn tick_fraction(tick_ms: f32, remaining_ms: f32) -> f32 {
    if !tick_ms.is_finite() || tick_ms <= 0.0 {
        return 0.0;
    }
    ((tick_ms - remaining_ms) / tick_ms).clamp(0.0, 1.0)
}

fn record_translation_leg(
    translation_legs: &mut Vec<MoverTranslationLeg>,
    start: Vec3,
    end: Vec3,
    start_tick_fraction: f32,
    end_tick_fraction: f32,
) {
    if start.is_finite()
        && end.is_finite()
        && (end - start).length_squared() > f32::EPSILON * f32::EPSILON
    {
        translation_legs.push(MoverTranslationLeg {
            start,
            end,
            start_tick_fraction,
            end_tick_fraction,
        });
    }
}

fn path_can_move(mover: &KinematicMoverComponent) -> bool {
    mover.waypoints.len() >= 2 && mover.speed_mps.is_finite() && mover.speed_mps > 0.0
}

fn segment_indices(mover: &KinematicMoverComponent) -> Option<(usize, usize)> {
    let from = usize::from(mover.segment_index);
    let to = if mover.direction_sign >= 0 {
        from.checked_add(1)?
    } else {
        from.checked_sub(1)?
    };
    (from < mover.waypoints.len() && to < mover.waypoints.len()).then_some((from, to))
}

fn handle_arrival_at_waypoint(mover: &mut KinematicMoverComponent) {
    let last = mover.waypoints.len().saturating_sub(1);
    let current = usize::from(mover.segment_index);
    if mover.target_segment == Some(mover.segment_index) {
        if mover.wait_ms.is_finite() && mover.wait_ms > 0.0 {
            mover.wait_remaining_ms = mover.wait_ms;
        } else {
            end_directed_run(mover);
        }
        return;
    }
    match mover.mode {
        // A reversal that brings a `once` mover back to its start ends the run
        // unstarted, so its trigger can run it again.
        KinematicMoverMode::Once if current == 0 && mover.direction_sign < 0 => {
            mover.started = false;
            mover.direction_sign = 1;
            mover.target_segment = None;
        }
        KinematicMoverMode::Once if current == last => {
            if mover.wait_ms.is_finite() && mover.wait_ms > 0.0 {
                mover.wait_remaining_ms = mover.wait_ms;
            } else {
                mover.completed = true;
            }
        }
        KinematicMoverMode::PingPong if current == 0 || current == last => {
            mover.direction_sign = if current == 0 { 1 } else { -1 };
            if mover.wait_ms.is_finite() && mover.wait_ms > 0.0 {
                mover.wait_remaining_ms = mover.wait_ms;
            }
        }
        _ => {}
    }
}

/// A mover sent to the waypoint it is at has run its course. One sent home, as
/// an auto-close sends it, ends unstarted, so its trigger can run it again.
fn end_directed_run(mover: &mut KinematicMoverComponent) {
    mover.target_segment = None;
    if mover.segment_index == 0 {
        mover.started = false;
        mover.direction_sign = 1;
    } else {
        mover.completed = true;
    }
}

fn position_for_phase(mover: &KinematicMoverComponent) -> Vec3 {
    if mover.waypoints.is_empty() {
        return Vec3::ZERO;
    }
    if mover.completed {
        return endpoint_position(mover);
    }
    if mover.wait_remaining_ms > 0.0 {
        return endpoint_position(mover);
    }
    let Some((from_index, to_index)) = segment_indices(mover) else {
        return endpoint_position(mover);
    };
    let from = mover.waypoints[from_index];
    let to = mover.waypoints[to_index];
    let length = (to - from).length();
    if !length.is_finite()
        || length <= KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH
        || mover.speed_mps <= 0.0
    {
        return from;
    }
    let duration_ms = (length / mover.speed_mps) * 1000.0;
    let fraction = (mover.segment_elapsed_ms / duration_ms).clamp(0.0, 1.0);
    from.lerp(to, fraction)
}

fn endpoint_position(mover: &KinematicMoverComponent) -> Vec3 {
    let index = usize::from(mover.segment_index).min(mover.waypoints.len().saturating_sub(1));
    mover.waypoints.get(index).copied().unwrap_or(Vec3::ZERO)
}

fn at_final_endpoint(mover: &KinematicMoverComponent) -> bool {
    usize::from(mover.segment_index) == mover.waypoints.len().saturating_sub(1)
}

fn mover_is_at_waypoint(mover: &KinematicMoverComponent, target: u16) -> bool {
    mover.segment_index == target && mover.segment_elapsed_ms <= f32::EPSILON
}

/// Re-express the current pose using a chosen traversal direction. The mover
/// stores the *from* waypoint as `segment_index`, so a reversal must switch
/// that cursor to the old destination as well as complement elapsed time.
fn reanchor_direction(mover: &mut KinematicMoverComponent, direction: i8) {
    let direction = if direction >= 0 { 1 } else { -1 };
    let Some((from, to)) = segment_indices(mover) else {
        // Reversing at an endpoint can request the direction that points
        // outside the path. A ping-pong mover must instead resume along its
        // only valid segment, rather than remain started at an immobile pose.
        let current = usize::from(mover.segment_index);
        let last = mover.waypoints.len().saturating_sub(1);
        mover.direction_sign = match current {
            0 => 1,
            _ if current == last => -1,
            _ => direction,
        };
        return;
    };
    let segment = mover.waypoints[to] - mover.waypoints[from];
    let length = segment.length();
    if !length.is_finite() || length <= KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH {
        mover.direction_sign = direction;
        return;
    }
    let duration_ms = (length / mover.speed_mps) * 1000.0;
    if !duration_ms.is_finite() || duration_ms <= 0.0 {
        mover.direction_sign = direction;
        return;
    }
    let elapsed = mover.segment_elapsed_ms.clamp(0.0, duration_ms);
    let traversed = elapsed / duration_ms;
    let lower_fraction = if from < to {
        traversed
    } else {
        1.0 - traversed
    };
    let low = from.min(to);
    let high = from.max(to);
    mover.direction_sign = direction;
    if direction > 0 {
        mover.segment_index = low as u16;
        mover.segment_elapsed_ms = lower_fraction * duration_ms;
    } else {
        mover.segment_index = high as u16;
        mover.segment_elapsed_ms = (1.0 - lower_fraction) * duration_ms;
    }
}

/// Host-only directional intent used when an automatic-return timer expires.
///
/// Automatic closing is not a blind reversal: every path, including a completed
/// once mover and a held ping-pong mover, resolves to the closed endpoint at
/// index zero. The resulting phase is replicated; the timer that chose it is
/// deliberately not.
fn travel_toward_closed_terminus(mover: &mut KinematicMoverComponent) {
    // Already home and unstarted (a `once` mover a reversal brought back): an
    // expiring countdown has nothing to close, and must not complete the run
    // its trigger can still start.
    if mover.waypoints.len() < 2 || (!mover.started && mover_is_at_closed_terminus(mover)) {
        return;
    }
    reanchor_direction(mover, -1);
    mover.target_segment = Some(0);
    mover.started = true;
    mover.completed = false;
    mover.blocked = false;
    mover.wait_remaining_ms = 0.0;
}

fn path_coordinate(mover: &KinematicMoverComponent) -> Option<f32> {
    let (from, to) = segment_indices(mover)?;
    let segment = mover.waypoints[to] - mover.waypoints[from];
    let length = segment.length();
    let duration_ms = (length / mover.speed_mps) * 1000.0;
    if !duration_ms.is_finite() || duration_ms <= 0.0 {
        return None;
    }
    let traversed = (mover.segment_elapsed_ms / duration_ms).clamp(0.0, 1.0);
    Some(if from < to {
        from as f32 + traversed
    } else {
        from as f32 - traversed
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec3};
    use postretro_entities::MoverCommand;

    const EPS: f32 = 1.0e-5;

    fn transform_at(position: Vec3) -> Transform {
        Transform {
            position,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }

    fn sample_mover(mode: KinematicMoverMode, wait_ms: f32) -> KinematicMoverComponent {
        KinematicMoverComponent::new(
            7,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0)],
                waypoint_names: vec!["start".to_string(), "finish".to_string()],
                speed_mps: 1.0,
                wait_ms,
                mode,
                started: true,
                spin_axis: Vec3::ZERO,
                initial_spin_rate_rad_s: 0.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        )
    }

    fn tick_component(
        component: KinematicMoverComponent,
        transform: Transform,
        dt: f32,
    ) -> (KinematicMoverComponent, Transform, MoverTickStateTable) {
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(transform);
        registry.set_component(id, component).unwrap();
        let mut table = MoverTickStateTable::default();
        run_kinematic_mover_tick(&mut registry, &mut table, dt);
        (
            registry
                .get_component::<KinematicMoverComponent>(id)
                .unwrap()
                .clone(),
            *registry.get_component::<Transform>(id).unwrap(),
            table,
        )
    }

    fn assert_vec3_approx(actual: Vec3, expected: Vec3) {
        assert!(
            (actual - expected).length() < EPS,
            "expected {expected:?}, got {actual:?}"
        );
    }

    fn assert_quat_approx(actual: Quat, expected: Quat) {
        assert!(
            (actual.dot(expected).abs() - 1.0).abs() < EPS,
            "expected {expected:?}, got {actual:?}"
        );
    }

    #[test]
    fn a_held_mover_keeps_its_phase_and_pose_and_publishes_at_rest() {
        let mut registry = EntityRegistry::new();
        let held = registry.spawn(transform_at(Vec3::ZERO));
        registry
            .set_component(held, sample_mover(KinematicMoverMode::PingPong, 0.0))
            .unwrap();
        let mut moving_phase = sample_mover(KinematicMoverMode::PingPong, 0.0);
        moving_phase.mover_id = 8;
        let moving = registry.spawn(transform_at(Vec3::ZERO));
        registry.set_component(moving, moving_phase).unwrap();
        let phase_before = registry
            .get_component::<KinematicMoverComponent>(held)
            .unwrap()
            .clone();

        let mut table = MoverTickStateTable::default();
        run_kinematic_mover_tick_holding(&mut registry, &mut table, 0.25, &[held]);

        let phase_after = registry
            .get_component::<KinematicMoverComponent>(held)
            .unwrap();
        assert_eq!(
            phase_after.segment_elapsed_ms,
            phase_before.segment_elapsed_ms
        );
        assert_vec3_approx(
            registry.get_component::<Transform>(held).unwrap().position,
            Vec3::ZERO,
        );
        let state = table.get(7).expect("the held mover publishes");
        assert_eq!(state.entity, held);
        assert_vec3_approx(state.transform.position, Vec3::ZERO);
        assert_eq!(state.tick_delta, Vec3::ZERO);
        assert_eq!(state.linear_velocity, Vec3::ZERO);
        assert_eq!(state.tick_rotation_delta, Quat::IDENTITY);

        assert_vec3_approx(
            registry
                .get_component::<Transform>(moving)
                .unwrap()
                .position,
            Vec3::new(0.25, 0.0, 0.0),
        );
        assert_vec3_approx(table.get(8).unwrap().tick_delta, Vec3::new(0.25, 0.0, 0.0));
    }

    fn pure_rotator(
        initial_spin_rate_rad_s: f32,
        spin_accel_rad_s2: f32,
    ) -> KinematicMoverComponent {
        KinematicMoverComponent::new(
            7,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO],
                waypoint_names: vec!["origin".to_string()],
                speed_mps: 0.0,
                wait_ms: 0.0,
                mode: KinematicMoverMode::Once,
                started: true,
                spin_axis: Vec3::Y,
                initial_spin_rate_rad_s,
                spin_accel_rad_s2,
                carry_yaw: true,
            },
        )
    }

    #[test]
    fn mover_driver_replays_same_seed_deterministically() {
        let seed = sample_mover(KinematicMoverMode::PingPong, 125.0);
        let mut a = (seed.clone(), transform_at(Vec3::ZERO));
        let mut b = (seed, transform_at(Vec3::ZERO));

        for dt in [0.1, 0.25, 0.4, 0.05, 0.33, 0.2] {
            let next_a = tick_component(a.0, a.1, dt);
            let next_b = tick_component(b.0, b.1, dt);
            assert_eq!(next_a.0, next_b.0);
            assert!((next_a.1.position - next_b.1.position).length() < EPS);
            a = (next_a.0, next_a.1);
            b = (next_b.0, next_b.1);
        }
    }

    #[test]
    fn docked_closed_requires_resting_unblocked_waypoint_zero_phase() {
        let mut mover = sample_mover(KinematicMoverMode::Once, 0.0);
        assert!(
            mover_is_docked_closed(&mover),
            "a just-spawned closed mover must occlude on its first render frame"
        );

        mover.was_active_this_tick = true;
        assert!(!mover_is_docked_closed(&mover));
        mover.was_active_this_tick = false;
        mover.current_linear_velocity = Vec3::X;
        assert!(!mover_is_docked_closed(&mover));
        mover.current_linear_velocity = Vec3::ZERO;
        mover.blocked = true;
        assert!(!mover_is_docked_closed(&mover));
    }

    #[test]
    fn docked_closed_waits_for_the_tick_after_closed_arrival() {
        let mut mover = sample_mover(KinematicMoverMode::Once, 0.0);
        // Travel the final quarter-second of the 2 m close leg. Arrival at the
        // close target ends the run, but that physical arrival tick still has
        // nonzero motion provenance and must over-draw.
        mover.segment_index = 1;
        mover.direction_sign = -1;
        mover.segment_elapsed_ms = 1_750.0;
        mover.target_segment = Some(0);
        let mut transform = transform_at(Vec3::new(0.25, 0.0, 0.0));

        advance_mover_phase_one_tick(&mut mover, &mut transform, 0.25);

        assert_eq!(mover.segment_index, 0);
        assert!(!mover.started);
        assert!(
            mover.was_active_this_tick,
            "arrival remains active this tick"
        );
        assert!(
            !mover_is_docked_closed(&mover),
            "the arrival tick must never cull against an interpolation endpoint that was ajar"
        );

        advance_mover_phase_one_tick(&mut mover, &mut transform, 0.25);

        assert!(!mover.was_active_this_tick, "settle tick is inactive");
        assert!(
            mover.current_linear_velocity.length() <= EPS,
            "the settle tick has no residual linear motion"
        );
        assert!(
            mover_is_docked_closed(&mover),
            "the first full closed-pose tick may occlude"
        );
    }

    // Regression: a door that closed itself ended completed, which `start` does
    // nothing to, so its trigger opened it once a level.
    #[test]
    fn a_mover_sent_home_opens_again_on_its_next_start() {
        for mode in [KinematicMoverMode::Once, KinematicMoverMode::PingPong] {
            for wait_ms in [0.0, 250.0] {
                let mut door = sample_mover(mode, wait_ms);
                door.segment_index = 1;
                let mut transform = transform_at(Vec3::X * 2.0);
                travel_toward_closed_terminus(&mut door);
                for _ in 0..12 {
                    advance_mover_phase_one_tick(&mut door, &mut transform, 0.25);
                }
                assert!(!door.started && !door.completed, "{mode:?} {wait_ms}");
                assert!(mover_is_docked_closed(&door), "{mode:?} {wait_ms}");

                apply_mover_command(&mut door, &MoverCommand::Start);
                advance_mover_phase_one_tick(&mut door, &mut transform, 0.25);
                assert!(transform.position.x > 0.0, "{mode:?} {wait_ms}");
            }
        }
    }

    #[test]
    fn docked_closed_predicate_is_conservative_across_mover_phase_rows() {
        let mut mover = sample_mover(KinematicMoverMode::Once, 0.0);

        assert!(mover.started, "fixture is start_on_spawn");
        assert!(
            mover_is_docked_closed(&mover),
            "a fresh closed start_on_spawn mover occludes before its first tick"
        );

        mover.started = false;
        assert!(
            mover_is_docked_closed(&mover),
            "the predicate intentionally remains independent of started"
        );

        mover.started = true;
        mover.was_active_this_tick = true;
        mover.current_linear_velocity = Vec3::X;
        assert!(
            !mover_is_docked_closed(&mover),
            "leaving the closed dock unblocks during the same frame"
        );

        mover.was_active_this_tick = false;
        mover.current_linear_velocity = Vec3::ZERO;
        mover.segment_elapsed_ms = f32::EPSILON * 2.0;
        assert!(
            !mover_is_docked_closed(&mover),
            "an ajar door is never an occluder even after a zero-motion hold"
        );

        mover.segment_index = 1;
        mover.segment_elapsed_ms = 500.0;
        mover.blocked = true;
        assert!(
            !mover_is_docked_closed(&mover),
            "an obstruction hold partway through the close leg stays visible through"
        );

        mover.blocked = false;
        mover.completed = true;
        mover.segment_elapsed_ms = 0.0;
        assert!(
            !mover_is_docked_closed(&mover),
            "a completed mover at the open terminus does not seal the portal"
        );

        mover.mode = KinematicMoverMode::PingPong;
        mover.segment_index = 0;
        mover.completed = false;
        mover.started = true;
        mover.was_active_this_tick = true;
        assert!(
            !mover_is_docked_closed(&mover),
            "a running ping-pong mover over-draws at its closed turnaround"
        );

        mover.started = false;
        mover.was_active_this_tick = false;
        assert!(
            mover_is_docked_closed(&mover),
            "a stopped ping-pong mover at the closed dock may seal"
        );

        mover.started = true;
        mover.wait_remaining_ms = 250.0;
        mover.was_active_this_tick = true;
        assert!(
            !mover_is_docked_closed(&mover),
            "an end-wait remains conservatively unblocked while its tick is active"
        );
    }

    #[test]
    fn blocked_mover_holds_phase_and_publishes_zero_motion_provenance() {
        let mut mover = sample_mover(KinematicMoverMode::PingPong, 0.0);
        mover.segment_elapsed_ms = 500.0;
        mover.current_linear_velocity = Vec3::X;
        mover.spin_axis = Vec3::Y;
        mover.spin_angle_rad = 0.75;
        mover.spin_rate_rad_s = 2.0;
        mover.spin_target_rate_rad_s = 2.0;
        mover.was_active_this_tick = true;
        mover.blocked = true;
        let mut transform = transform_at(Vec3::ZERO);

        let pose = advance_mover_phase_one_tick(&mut mover, &mut transform, 0.25);

        assert_vec3_approx(transform.position, Vec3::new(0.5, 0.0, 0.0));
        assert_quat_approx(transform.rotation, Quat::from_rotation_y(0.75));
        assert!(mover.blocked);
        assert!((mover.segment_elapsed_ms - 500.0).abs() < EPS);
        assert_eq!(mover.current_linear_velocity, Vec3::ZERO);
        assert_eq!(mover.spin_angle_before_tick_rad, 0.75);
        assert!(!mover.was_active_this_tick);
        assert_eq!(pose.tick_delta, Vec3::ZERO);
        assert_eq!(pose.linear_velocity, Vec3::ZERO);
        assert_eq!(pose.angular_velocity, Vec3::ZERO);
        assert_eq!(pose.tick_rotation_delta, Quat::IDENTITY);
    }

    #[test]
    fn completed_mover_clears_stale_block_before_its_noop_tick() {
        let mut mover = sample_mover(KinematicMoverMode::Once, 0.0);
        mover.completed = true;
        mover.blocked = true;
        let mut transform = transform_at(Vec3::ZERO);

        let pose = advance_mover_phase_one_tick(&mut mover, &mut transform, 0.25);

        assert!(!mover.blocked);
        assert_eq!(pose.tick_delta, Vec3::ZERO);
        assert_eq!(pose.linear_velocity, Vec3::ZERO);
    }

    #[test]
    fn spin_driver_is_deterministic_and_wraps_angle() {
        let mut a = (
            pure_rotator(std::f32::consts::TAU + 0.5, 0.0),
            transform_at(Vec3::ZERO),
        );
        let mut b = a.clone();

        for dt in [0.25, 1.0, 0.5, 0.75] {
            let next_a = tick_component(a.0, a.1, dt);
            let next_b = tick_component(b.0, b.1, dt);
            assert!((next_a.0.spin_angle_rad - next_b.0.spin_angle_rad).abs() < EPS);
            assert_quat_approx(next_a.1.rotation, next_b.1.rotation);
            a = (next_a.0, next_a.1);
            b = (next_b.0, next_b.1);
        }

        let (mover, transform, _) = tick_component(
            pure_rotator(std::f32::consts::TAU + 0.5, 0.0),
            transform_at(Vec3::ZERO),
            1.0,
        );
        assert!((mover.spin_angle_rad - 0.5).abs() < EPS);
        assert!((0.0..std::f32::consts::TAU).contains(&mover.spin_angle_rad));
        assert_quat_approx(transform.rotation, Quat::from_rotation_y(0.5));
    }

    #[test]
    fn mid_spin_phase_replay_reproduces_orientation_and_pose_kinematics() {
        let (mid_phase, mid_transform, _) =
            tick_component(pure_rotator(2.0, 0.0), transform_at(Vec3::ZERO), 0.35);
        let replay_pose = mover_pose_for_current_phase(mid_transform, &mid_phase, 0.2);
        assert_vec3_approx(replay_pose.angular_velocity, Vec3::Y * 2.0);
        assert_quat_approx(replay_pose.tick_rotation_delta, Quat::from_rotation_y(0.7));
        assert!(replay_pose.carry_yaw);

        let mut a = (mid_phase.clone(), mid_transform);
        let mut b = (mid_phase, mid_transform);
        for dt in [0.1, 0.3, 0.2] {
            let next_a = tick_component(a.0, a.1, dt);
            let next_b = tick_component(b.0, b.1, dt);
            assert!((next_a.0.spin_angle_rad - next_b.0.spin_angle_rad).abs() < EPS);
            assert_vec3_approx(next_a.2.get(7).unwrap().angular_velocity, Vec3::Y * 2.0);
            assert_quat_approx(next_a.1.rotation, next_b.1.rotation);
            a = (next_a.0, next_a.1);
            b = (next_b.0, next_b.1);
        }
    }

    #[test]
    fn spin_rate_ramp_clamps_without_overshoot_and_snaps_at_zero_acceleration() {
        let mut ramped = pure_rotator(0.0, 4.0);
        ramped.spin_target_rate_rad_s = 3.0;
        let (ramped, transform, table) = tick_component(ramped, transform_at(Vec3::ZERO), 0.5);
        assert!((ramped.spin_rate_rad_s - 2.0).abs() < EPS);
        assert!((ramped.spin_angle_rad - 1.0).abs() < EPS);
        assert_vec3_approx(table.get(7).unwrap().angular_velocity, Vec3::Y * 2.0);
        assert_quat_approx(transform.rotation, Quat::from_rotation_y(1.0));

        let (ramped, transform, _) = tick_component(ramped, transform, 0.5);
        assert!((ramped.spin_rate_rad_s - 3.0).abs() < EPS);
        assert!((ramped.spin_angle_rad - 2.5).abs() < EPS);
        assert_quat_approx(transform.rotation, Quat::from_rotation_y(2.5));

        let mut snapped = pure_rotator(1.0, 0.0);
        snapped.spin_target_rate_rad_s = 4.0;
        let (snapped, transform, _) = tick_component(snapped, transform_at(Vec3::ZERO), 0.25);
        assert!((snapped.spin_rate_rad_s - 4.0).abs() < EPS);
        assert!((snapped.spin_angle_rad - 1.0).abs() < EPS);
        assert_quat_approx(transform.rotation, Quat::from_rotation_y(1.0));

        let mut reversing = pure_rotator(2.0, 3.0);
        reversing.spin_target_rate_rad_s = -1.0;
        let (reversing, transform, _) = tick_component(reversing, transform_at(Vec3::ZERO), 0.5);
        assert!((reversing.spin_rate_rad_s - 0.5).abs() < EPS);
        assert!((reversing.spin_angle_rad - 0.25).abs() < EPS);

        let (reversing, _, _) = tick_component(reversing, transform, 0.5);
        assert!((reversing.spin_rate_rad_s + 1.0).abs() < EPS);
    }

    #[test]
    fn set_spin_rate_ramps_through_zero_to_signed_target_and_snaps_without_acceleration() {
        let mut reversing = pure_rotator(std::f32::consts::PI, std::f32::consts::PI);
        apply_mover_command(&mut reversing, &MoverCommand::SetSpinRate(-180.0));
        assert!((reversing.spin_target_rate_rad_s + std::f32::consts::PI).abs() < EPS);

        let (reversing, transform, _) = tick_component(reversing, transform_at(Vec3::ZERO), 0.5);
        assert!((reversing.spin_rate_rad_s - std::f32::consts::FRAC_PI_2).abs() < EPS);

        let (reversing, transform, _) = tick_component(reversing, transform, 0.5);
        assert!(reversing.spin_rate_rad_s.abs() < EPS);

        let (reversing, _, _) = tick_component(reversing, transform, 0.5);
        assert!((reversing.spin_rate_rad_s + std::f32::consts::FRAC_PI_2).abs() < EPS);

        let mut snapped = pure_rotator(1.0, 0.0);
        apply_mover_command(&mut snapped, &MoverCommand::SetSpinRate(90.0));
        assert!((snapped.spin_rate_rad_s - 1.0).abs() < EPS);
        let (snapped, _, _) = tick_component(snapped, transform_at(Vec3::ZERO), 0.25);
        assert!((snapped.spin_rate_rad_s - std::f32::consts::FRAC_PI_2).abs() < EPS);
    }

    #[test]
    fn mid_ramp_phase_replay_reproduces_rate_and_orientation() {
        let mut seed = pure_rotator(0.0, 1.5);
        seed.spin_target_rate_rad_s = 4.0;
        let (mid_phase, mid_transform, _) = tick_component(seed, transform_at(Vec3::ZERO), 0.75);
        assert!((mid_phase.spin_rate_rad_s - 1.125).abs() < EPS);

        let mut a = (mid_phase.clone(), mid_transform);
        let mut b = (mid_phase, mid_transform);
        for dt in [0.25, 0.5, 0.75] {
            let next_a = tick_component(a.0, a.1, dt);
            let next_b = tick_component(b.0, b.1, dt);
            assert!((next_a.0.spin_rate_rad_s - next_b.0.spin_rate_rad_s).abs() < EPS);
            assert!(
                (next_a.0.spin_target_rate_rad_s - next_b.0.spin_target_rate_rad_s).abs() < EPS
            );
            assert!((next_a.0.spin_angle_rad - next_b.0.spin_angle_rad).abs() < EPS);
            assert_quat_approx(next_a.1.rotation, next_b.1.rotation);
            a = (next_a.0, next_a.1);
            b = (next_b.0, next_b.1);
        }
    }

    #[test]
    fn spin_and_translation_compose_into_one_mover_pose() {
        let mover = KinematicMoverComponent::new(
            7,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0)],
                waypoint_names: vec!["start".to_string(), "finish".to_string()],
                speed_mps: 1.0,
                wait_ms: 0.0,
                mode: KinematicMoverMode::PingPong,
                started: true,
                spin_axis: Vec3::Y,
                initial_spin_rate_rad_s: std::f32::consts::PI,
                spin_accel_rad_s2: 0.0,
                carry_yaw: true,
            },
        );

        let (mover, transform, table) = tick_component(mover, transform_at(Vec3::ZERO), 0.5);
        let state = table.get(7).unwrap();
        assert_vec3_approx(transform.position, Vec3::new(0.5, 0.0, 0.0));
        assert_quat_approx(
            transform.rotation,
            Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        );
        assert_vec3_approx(state.tick_delta, Vec3::new(0.5, 0.0, 0.0));
        assert_vec3_approx(state.angular_velocity, Vec3::Y * std::f32::consts::PI);
        assert_quat_approx(
            state.tick_rotation_delta,
            Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        );
        assert!(state.carry_yaw);
        assert!(!mover.completed);
    }

    #[test]
    fn pure_rotator_spins_without_completing_its_non_traversable_path() {
        let (mover, transform, table) =
            tick_component(pure_rotator(2.0, 0.0), transform_at(Vec3::ZERO), 1.0);
        assert!(!mover.completed);
        assert_vec3_approx(transform.position, Vec3::ZERO);
        assert_quat_approx(transform.rotation, Quat::from_rotation_y(2.0));
        assert_vec3_approx(table.get(7).unwrap().angular_velocity, Vec3::Y * 2.0);
    }

    // Regression: linear completion used to erase the rotation already applied
    // earlier in the same tick from the published mover pose.
    #[test]
    fn once_movers_publish_final_tick_rotation_then_stop() {
        let once = KinematicMoverComponent::new(
            7,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO, Vec3::X],
                waypoint_names: vec!["start".to_string(), "finish".to_string()],
                speed_mps: 1.0,
                wait_ms: 0.0,
                mode: KinematicMoverMode::Once,
                started: true,
                spin_axis: Vec3::Y,
                initial_spin_rate_rad_s: 1.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        );
        let (once, transform, table) = tick_component(once, transform_at(Vec3::ZERO), 1.0);
        assert!(once.completed);
        assert!((once.spin_angle_rad - 1.0).abs() < EPS);
        let live_completion_pose = table.pose(7).unwrap();
        assert_vec3_approx(live_completion_pose.angular_velocity, Vec3::Y);
        assert_quat_approx(
            live_completion_pose.tick_rotation_delta,
            Quat::from_rotation_y(1.0),
        );
        let reconstructed_completion_pose = mover_pose_for_current_phase(transform, &once, 1.0);
        assert_eq!(
            live_completion_pose.transform,
            reconstructed_completion_pose.transform
        );
        assert_vec3_approx(
            live_completion_pose.tick_delta,
            reconstructed_completion_pose.tick_delta,
        );
        assert_vec3_approx(
            reconstructed_completion_pose.angular_velocity,
            live_completion_pose.angular_velocity,
        );
        assert_quat_approx(
            reconstructed_completion_pose.tick_rotation_delta,
            live_completion_pose.tick_rotation_delta,
        );

        let (once, transform_after_stop, table) = tick_component(once, transform, 0.5);
        assert!((once.spin_angle_rad - 1.0).abs() < EPS);
        assert_quat_approx(transform_after_stop.rotation, transform.rotation);
        assert_vec3_approx(table.get(7).unwrap().angular_velocity, Vec3::ZERO);
        assert_quat_approx(table.get(7).unwrap().tick_rotation_delta, Quat::IDENTITY);
        let completed_pose = mover_pose_for_current_phase(transform_after_stop, &once, 0.5);
        assert_vec3_approx(completed_pose.angular_velocity, Vec3::ZERO);
        assert_quat_approx(completed_pose.tick_rotation_delta, Quat::IDENTITY);

        let ping_pong = KinematicMoverComponent::new(
            7,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO, Vec3::X],
                waypoint_names: vec!["start".to_string(), "finish".to_string()],
                speed_mps: 1.0,
                wait_ms: 0.0,
                mode: KinematicMoverMode::PingPong,
                started: true,
                spin_axis: Vec3::Y,
                initial_spin_rate_rad_s: 1.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        );
        let (ping_pong, transform, _) = tick_component(ping_pong, transform_at(Vec3::ZERO), 1.0);
        let (ping_pong, _, table) = tick_component(ping_pong, transform, 0.5);
        assert!(!ping_pong.completed);
        assert!((ping_pong.spin_angle_rad - 1.5).abs() < EPS);
        assert_vec3_approx(table.get(7).unwrap().angular_velocity, Vec3::Y);
    }

    // Regression: replay gated the just-finished tick through post-command
    // started/completed flags, so transition snapshots described a different tick
    // from the live carry table.
    #[test]
    fn post_command_phase_reconstructs_the_tick_that_actually_ran() {
        for command in [
            MoverCommand::Stop,
            MoverCommand::Reverse,
            MoverCommand::GoToPathNode("start".to_string()),
        ] {
            let mover = KinematicMoverComponent::new(
                7,
                postretro_entities::KinematicMoverConfig {
                    waypoints: vec![Vec3::ZERO, Vec3::X],
                    waypoint_names: vec!["start".to_string(), "finish".to_string()],
                    speed_mps: 1.0,
                    wait_ms: 0.0,
                    mode: KinematicMoverMode::PingPong,
                    started: true,
                    spin_axis: Vec3::Y,
                    initial_spin_rate_rad_s: 1.0,
                    spin_accel_rad_s2: 0.0,
                    carry_yaw: true,
                },
            );
            let (mut mover, transform, table) =
                tick_component(mover, transform_at(Vec3::ZERO), 0.25);
            let live = table.pose(7).unwrap();

            apply_mover_command(&mut mover, &command);
            let replay = mover_pose_for_current_phase(transform, &mover, 0.25);

            assert_vec3_approx(replay.tick_delta, live.tick_delta);
            assert_vec3_approx(replay.angular_velocity, live.angular_velocity);
            assert_quat_approx(replay.tick_rotation_delta, live.tick_rotation_delta);
        }

        let mut stopped = pure_rotator(1.0, 0.0);
        stopped.started = false;
        let (mut stopped, transform, table) =
            tick_component(stopped, transform_at(Vec3::ZERO), 0.25);
        assert_quat_approx(table.pose(7).unwrap().tick_rotation_delta, Quat::IDENTITY);
        apply_mover_command(&mut stopped, &MoverCommand::Start);
        let replay = mover_pose_for_current_phase(transform, &stopped, 0.25);
        assert_quat_approx(replay.tick_rotation_delta, Quat::IDENTITY);
        assert_vec3_approx(replay.angular_velocity, Vec3::ZERO);
    }

    // Regression: rate*dt reported rotation that the wrapped f32 phase did not
    // actually apply, especially below phase precision and at huge finite rates.
    #[test]
    fn tick_rotation_delta_matches_the_transform_rotation_exactly() {
        for (start_angle, rate, dt) in [(1.0, f32::EPSILON * 0.25, 0.25), (5.75, 3.0e30, 1.0e-20)] {
            let mut mover = pure_rotator(rate, 0.0);
            mover.spin_angle_rad = start_angle;
            let start_rotation = Quat::from_rotation_y(start_angle);
            let start_transform = Transform {
                rotation: start_rotation,
                ..transform_at(Vec3::ZERO)
            };
            let (_, transform, table) = tick_component(mover, start_transform, dt);
            let delta = table.get(7).unwrap().tick_rotation_delta;

            assert_quat_approx(delta * start_rotation, transform.rotation);
        }
    }

    #[test]
    fn stop_freezes_spin_and_start_resumes_retained_rate_phase() {
        let mut mover = pure_rotator(std::f32::consts::PI, std::f32::consts::PI);
        apply_mover_command(&mut mover, &MoverCommand::SetSpinRate(0.0));
        assert!(
            mover.spin_rate_rad_s > 0.0,
            "set_spin_rate(0) must not hard-stop"
        );
        assert!(mover.spin_target_rate_rad_s.abs() < EPS);
        let (mut mover, transform, _) = tick_component(mover, transform_at(Vec3::ZERO), 0.25);
        assert!((mover.spin_rate_rad_s - std::f32::consts::FRAC_PI_2 * 1.5).abs() < EPS);

        apply_mover_command(&mut mover, &MoverCommand::Stop);
        let retained_rate = mover.spin_rate_rad_s;
        let retained_target = mover.spin_target_rate_rad_s;
        let retained_angle = mover.spin_angle_rad;
        let (mut mover, frozen_transform, table) = tick_component(mover, transform, 0.5);
        assert!((mover.spin_rate_rad_s - retained_rate).abs() < EPS);
        assert!((mover.spin_target_rate_rad_s - retained_target).abs() < EPS);
        assert!((mover.spin_angle_rad - retained_angle).abs() < EPS);
        assert_quat_approx(frozen_transform.rotation, transform.rotation);
        assert_vec3_approx(table.get(7).unwrap().angular_velocity, Vec3::ZERO);
        assert_quat_approx(table.get(7).unwrap().tick_rotation_delta, Quat::IDENTITY);
        let stopped_replay_pose = mover_pose_for_current_phase(frozen_transform, &mover, 0.5);
        assert_vec3_approx(stopped_replay_pose.angular_velocity, Vec3::ZERO);
        assert_quat_approx(stopped_replay_pose.tick_rotation_delta, Quat::IDENTITY);

        apply_mover_command(&mut mover, &MoverCommand::Start);
        let (mover, resumed_transform, table) = tick_component(mover, frozen_transform, 0.5);
        assert!(
            mover.spin_rate_rad_s > 0.0,
            "resumed mover should keep ramping to rest"
        );
        assert!(mover.spin_rate_rad_s < retained_rate);
        assert!(mover.spin_target_rate_rad_s.abs() < EPS);
        assert!(mover.spin_angle_rad > retained_angle);
        assert_quat_approx(
            resumed_transform.rotation,
            Quat::from_rotation_y(mover.spin_angle_rad),
        );
        assert_vec3_approx(
            table.get(7).unwrap().angular_velocity,
            Vec3::Y * mover.spin_rate_rad_s,
        );
    }

    #[test]
    fn once_stops_at_final_waypoint() {
        let mover = sample_mover(KinematicMoverMode::Once, 0.0);
        let (mover, transform, table) = tick_component(mover, transform_at(Vec3::ZERO), 5.0);

        assert!(mover.completed);
        assert!((transform.position - Vec3::new(2.0, 0.0, 0.0)).length() < EPS);
        let state = table.get(7).expect("mover state should publish");
        assert!((state.tick_delta - Vec3::new(2.0, 0.0, 0.0)).length() < EPS);
    }

    #[test]
    fn ping_pong_reverses_at_endpoint() {
        let mover = sample_mover(KinematicMoverMode::PingPong, 0.0);
        let (mover, transform, _) = tick_component(mover, transform_at(Vec3::ZERO), 2.5);

        assert_eq!(mover.direction_sign, -1);
        assert_eq!(mover.segment_index, 1);
        assert!((transform.position - Vec3::new(1.5, 0.0, 0.0)).length() < EPS);
    }

    // Regression: a fast ping-pong mover could cross both termini and finish
    // between them, so post-phase comparison lost the Opened edge entirely.
    #[test]
    fn high_speed_ping_pong_publishes_each_endpoint_arrival_once() {
        let mover = sample_mover(KinematicMoverMode::PingPong, 0.0);

        let (_, _, table) = tick_component(mover, transform_at(Vec3::ZERO), 4.5);
        let events: Vec<_> = table.terminus_events().collect();

        assert_eq!(
            events
                .iter()
                .filter(|(kind, _)| *kind == MoverEventKind::Opened)
                .count(),
            1
        );
        assert_eq!(
            events
                .iter()
                .filter(|(kind, _)| *kind == MoverEventKind::Closed)
                .count(),
            1
        );
    }

    // Regression: level unload cleared tick poses but retained crusher cadence
    // under a reused mover/victim identity pair.
    #[test]
    fn level_clear_drops_blocking_cadence_as_well_as_tick_poses() {
        let mut table = MoverTickStateTable::default();
        let mut registry = EntityRegistry::new();
        let mover = registry.spawn(Transform::default());
        let victim = registry.spawn(Transform::default());
        table.blocking_state.seed_test_cadence(mover, victim);
        table.blocking_state.note_agent_yield(victim, 7);
        table.yield_agent_as_corpse(victim, 7);

        table.clear();

        assert!(table.blocking_state.is_empty());
    }

    #[test]
    fn endpoint_waits_are_honored() {
        let mover = sample_mover(KinematicMoverMode::PingPong, 500.0);
        let (mover, transform, _) = tick_component(mover, transform_at(Vec3::ZERO), 2.25);

        assert_eq!(mover.direction_sign, -1);
        assert_eq!(mover.segment_index, 1);
        assert!((mover.wait_remaining_ms - 250.0).abs() < EPS);
        assert!((transform.position - Vec3::new(2.0, 0.0, 0.0)).length() < EPS);

        let (mover, transform, _) = tick_component(mover, transform, 0.5);
        assert_eq!(mover.direction_sign, -1);
        assert!((transform.position - Vec3::new(1.75, 0.0, 0.0)).length() < EPS);
    }

    #[test]
    fn reverse_reanchors_without_teleporting_and_heads_back() {
        let mut mover = sample_mover(KinematicMoverMode::PingPong, 0.0);
        let mut transform = transform_at(Vec3::ZERO);
        advance_mover_phase_one_tick(&mut mover, &mut transform, 0.7);
        let position_before_reverse = transform.position;

        apply_mover_command(&mut mover, &MoverCommand::Reverse);
        assert!((position_for_phase(&mover) - position_before_reverse).length() < EPS);
        assert_eq!(mover.direction_sign, -1);

        advance_mover_phase_one_tick(&mut mover, &mut transform, 0.1);
        assert!(
            transform.position.x < position_before_reverse.x,
            "reversed mover should move toward the prior waypoint"
        );
    }

    #[test]
    fn reverse_at_ping_pong_endpoint_resumes_inward() {
        let mut mover = sample_mover(KinematicMoverMode::PingPong, 0.0);
        let mut transform = transform_at(Vec3::ZERO);

        apply_mover_command(&mut mover, &MoverCommand::Reverse);

        // The normalized reverse phase is segment 1 -> 0 at its destination
        // (the initial endpoint), so the next tick resumes inward.
        assert_eq!(mover.segment_index, 1);
        assert_eq!(mover.direction_sign, -1);
        assert!((position_for_phase(&mover) - Vec3::ZERO).length() < EPS);

        advance_mover_phase_one_tick(&mut mover, &mut transform, 0.1);
        assert!(mover.started);
        assert!(
            transform.position.x > 0.0,
            "a reversed endpoint mover should resume along its valid inward segment"
        );
    }

    #[test]
    fn go_to_initial_path_node_reanchors_mid_segment_without_teleporting() {
        let mut mover = sample_mover(KinematicMoverMode::PingPong, 0.0);
        let mut transform = transform_at(Vec3::ZERO);
        advance_mover_phase_one_tick(&mut mover, &mut transform, 0.7);
        let position_before_command = transform.position;

        apply_mover_command(&mut mover, &MoverCommand::GoToPathNode("start".to_string()));
        assert_eq!(mover.target_segment, Some(0));
        assert!((position_for_phase(&mover) - position_before_command).length() < EPS);

        advance_mover_phase_one_tick(&mut mover, &mut transform, 0.1);
        assert!(transform.position.x < position_before_command.x);
    }

    #[test]
    fn go_to_path_node_moves_to_named_node_waits_then_holds() {
        let mut mover = KinematicMoverComponent::new(
            7,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![
                    Vec3::ZERO,
                    Vec3::new(2.0, 0.0, 0.0),
                    Vec3::new(4.0, 0.0, 0.0),
                ],
                waypoint_names: vec!["a".to_string(), "b".to_string(), "c".to_string()],
                speed_mps: 1.0,
                wait_ms: 250.0,
                mode: KinematicMoverMode::PingPong,
                started: true,
                spin_axis: Vec3::ZERO,
                initial_spin_rate_rad_s: 0.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        );
        let mut transform = transform_at(Vec3::ZERO);

        apply_mover_command(&mut mover, &MoverCommand::GoToPathNode("c".to_string()));
        assert_eq!(mover.target_segment, Some(2));
        advance_mover_phase_one_tick(&mut mover, &mut transform, 4.0);
        assert!((transform.position - Vec3::new(4.0, 0.0, 0.0)).length() < EPS);
        assert_eq!(mover.target_segment, Some(2));
        assert!(!mover.completed);

        advance_mover_phase_one_tick(&mut mover, &mut transform, 0.25);
        assert_eq!(mover.target_segment, None);
        assert!(mover.completed);
        assert!((transform.position - Vec3::new(4.0, 0.0, 0.0)).length() < EPS);
    }

    #[test]
    fn unknown_path_node_preserves_existing_target_and_phase() {
        let mut mover = sample_mover(KinematicMoverMode::PingPong, 0.0);
        mover.target_segment = Some(1);
        mover.segment_elapsed_ms = 500.0;
        let before = mover.clone();

        apply_mover_command(
            &mut mover,
            &MoverCommand::GoToPathNode("missing".to_string()),
        );

        assert_eq!(mover, before);
    }

    #[test]
    fn mover_driver_replays_targeted_motion_deterministically() {
        let mut seed = KinematicMoverComponent::new(
            7,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![
                    Vec3::ZERO,
                    Vec3::new(2.0, 0.0, 0.0),
                    Vec3::new(4.0, 0.0, 0.0),
                ],
                waypoint_names: vec!["a".to_string(), "b".to_string(), "c".to_string()],
                speed_mps: 1.0,
                wait_ms: 100.0,
                mode: KinematicMoverMode::PingPong,
                started: true,
                spin_axis: Vec3::ZERO,
                initial_spin_rate_rad_s: 0.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        );
        apply_mover_command(&mut seed, &MoverCommand::GoToPathNode("c".to_string()));
        let mut a = (seed.clone(), transform_at(Vec3::ZERO));
        let mut b = (seed, transform_at(Vec3::ZERO));

        for dt in [0.1, 0.25, 0.4, 0.05, 0.33, 0.2, 3.0] {
            let next_a = tick_component(a.0, a.1, dt);
            let next_b = tick_component(b.0, b.1, dt);
            assert_eq!(next_a.0, next_b.0);
            assert!((next_a.1.position - next_b.1.position).length() < EPS);
            a = (next_a.0, next_a.1);
            b = (next_b.0, next_b.1);
        }
    }

    #[test]
    fn near_zero_ping_pong_segment_completes_without_spinning() {
        let mover = KinematicMoverComponent::new(
            7,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![
                    Vec3::ZERO,
                    Vec3::new(KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH * 0.5, 0.0, 0.0),
                ],
                waypoint_names: vec!["start".to_string(), "finish".to_string()],
                speed_mps: 1.0,
                wait_ms: 0.0,
                mode: KinematicMoverMode::PingPong,
                started: true,
                spin_axis: Vec3::ZERO,
                initial_spin_rate_rad_s: 0.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        );

        let (mover, transform, table) = tick_component(mover, transform_at(Vec3::ZERO), 1.0);

        assert!(mover.completed);
        assert_eq!(mover.segment_index, 1);
        assert!(
            transform.position.length() <= KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH,
            "degenerate mover should stop at the bad segment endpoint, got {:?}",
            transform.position
        );
        let state = table.get(7).expect("mover state should publish");
        assert!(
            state.tick_delta.length() <= KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH,
            "degenerate mover should not accumulate tick delta, got {:?}",
            state.tick_delta
        );
    }
}
