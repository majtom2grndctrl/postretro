// Host-side delay-buffered presentation of connected-client pawns (Fix B).
// See: context/lib/networking.md
//
// Code-adjacent rationale not covered there:
//
// Sub-tick smoothness: the host renders well above tick rate (measured 250-330 fps).
// Sampling at an INTEGER target tick would only change the presented pose once per 60 Hz
// tick — it would step across the ~4-5 render frames per tick and reproduce the
// choppiness this module exists to remove. Instead the render target is FRACTIONAL:
// `(newest_recorded_tick - delay) + alpha`, where `alpha` sweeps [0, 1) across the render
// frames between two authoritative ticks. The buffer lerps/slerps between the two
// bracketing authoritative samples at that fraction, so the presented pose advances
// smoothly per render frame rather than per tick.
//
// Authority must never see the delayed pose: `run_host_movement_tick` reads the pawn's
// registry `Transform` as its start-of-tick position, and snapshot serialization reads it
// to replicate the authoritative pose. Three seams enforce this per frame:
//   1. record  — after each fixed tick's movement, capture the authoritative `Transform`
//                 into the buffer (keyed by `NetworkId`).
//   2. restore — before the tick loop (and thus before serialize), rewrite the registry
//                 `Transform` from the buffer's newest authoritative sample, undoing the
//                 previous frame's presentation write.
//   3. present — after serialize, sample the buffer at the delayed fractional target and
//                 write it via `set_presentation_transform` (which seeds `previous ==
//                 current`, so the render blend reproduces the sampled pose at any alpha).

use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, EntityRegistry, Transform,
    components::mesh::MeshComponent,
};

use super::NetworkIdAllocator;
use super::command_queue::{INPUT_BUFFER_TARGET, MovementOwners};
use super::interpolation::{
    ObservedTeleport, PresentedPose, RemoteInterpolationBuffer, TeleportSample, TransformSample,
};
use crate::collision::CollisionWorld;
use crate::collision::moving::{MoverCollider, MoverPoseSource};
use crate::kinematic_mover::MoverTickStateTable;
use crate::scripting_systems::hit_zones::HitZoneStore;
use postretro_foundation::GroundRef;

/// Delay, in host authoritative ticks, between a client pawn's newest recorded pose
/// and the pose the host presents. Reuses the input playout margin (`INPUT_BUFFER_TARGET`,
/// ~2 ticks / ~33 ms) so input playout and remote presentation share one latency budget.
/// Tunable per the plan's "Fix B host clock source" open question.
pub(crate) const PRESENTATION_DELAY_TICKS: u32 = INPUT_BUFFER_TARGET as u32;

/// Record each connected-client pawn's authoritative `Transform` for `tick` into the
/// buffer, keyed by the pawn's stable `NetworkId`. Call once per completed fixed tick,
/// AFTER movement has written the authoritative pose and BEFORE the tick stamp advances,
/// so `tick` names the tick whose end-of-tick pose this sample carries.
///
/// A pawn with no allocated `NetworkId` or no live `Transform` (a stale id racing a
/// despawn) contributes no sample. Each sample also keeps the tick's player velocity
/// and avatar aim pitch, so the presented avatar's heading and aim come from the same
/// delayed sample as its pose (see [`present_client_pawns`]). Dense per-tick samples
/// keep the presentation in the buffer's interpolate branch, never the
/// velocity-extrapolation branch.
///
/// A pawn standing on a mover also records that mover's end-of-tick pose from
/// `mover_states` under the same `tick` label, so the delayed sample is placed
/// relative to the mover pose of its own tick (pin P11).
pub fn record_client_pawn_poses(
    buffer: &mut RemoteInterpolationBuffer,
    owners: &MovementOwners,
    allocator: &NetworkIdAllocator,
    registry: &EntityRegistry,
    mover_states: &MoverTickStateTable,
    tick: u32,
) {
    for (pawn, _client_id) in owners.iter() {
        let Some(network_id) = allocator.network_id_for_entity(pawn) else {
            continue;
        };
        let Ok(transform) = registry.get_component::<Transform>(pawn) else {
            continue;
        };
        let movement = registry
            .get_component::<postretro_foundation::PlayerMovementComponent>(pawn)
            .ok();
        // This tick's pose pass has already written the remote aim pitch.
        let aim_pitch = registry
            .get_component::<MeshComponent>(pawn)
            .ok()
            .and_then(|mesh| mesh.pose_inputs)
            .map_or(0.0, |inputs| inputs.aim_pitch);
        let ground = movement.map(|movement| movement.ground);
        if let Some(GroundRef::Mover(mover_id)) = ground
            && let Some(mover) = mover_states.get(mover_id)
        {
            buffer
                .host_mover_poses
                .record(mover_id, mover.entity, tick, mover.transform);
        }
        buffer.record(
            network_id,
            TransformSample {
                ground,
                teleport: movement.map(|movement| TeleportSample {
                    generation: movement.teleport.generation,
                    last_teleporter: movement.teleport.last_teleporter,
                }),
                server_tick: tick,
                transform: *transform,
                intrinsic_velocity: movement.map(|movement| movement.velocity),
                stance: movement.map(crate::sim::LocomotionStance::from_movement),
                capsule_half_height: movement.map(|movement| movement.capsule.half_height),
                eye_height: movement.map(|movement| movement.capsule.eye_height),
                aim_pitch,
            },
        );
    }
}

/// Drain after each authoritative tick's [`record_client_pawn_poses`] and before the
/// audio step. Each recorded tick is one host sample, so every generation change
/// between consecutive ticks is its own observed change, reported at that sample's
/// authoritative arrival pose.
pub fn take_client_pawn_teleports(
    buffer: &mut RemoteInterpolationBuffer,
    owners: &MovementOwners,
    allocator: &NetworkIdAllocator,
) -> Vec<ObservedTeleport> {
    buffer.take_observed_teleports(|network_id| {
        let pawn = allocator.entity_for_network_id(network_id)?;
        owners.owner_of(pawn).map(|_| pawn)
    })
}

/// Rewrite each connected-client pawn's registry `Transform` from the buffer's newest
/// authoritative sample. Call before the fixed-tick loop (and thus before movement and
/// snapshot serialization read the pawn) to undo the previous frame's delayed presentation
/// write, so authoritative reads never see a delayed pose. A pawn with no buffered sample
/// yet (freshly spawned, no tick recorded) keeps its live registry pose.
///
/// Precondition: this recovers the TRUE authoritative pose only because every
/// authoritative `Transform` write to an owned client pawn happens inside the fixed-tick
/// loop and is captured by that tick's end-of-tick `record`. A write that lands AFTER the
/// tick loop but before the next frame's restore — e.g. a same-`EntityId` respawn or
/// teleport of a still-owned pawn — is not in the buffer yet and would be silently
/// reverted by this function on the very next frame.
pub fn restore_client_pawn_authoritative_poses(
    buffer: &RemoteInterpolationBuffer,
    owners: &MovementOwners,
    allocator: &NetworkIdAllocator,
    registry: &mut EntityRegistry,
) {
    for (pawn, _client_id) in owners.iter() {
        let Some(network_id) = allocator.network_id_for_entity(pawn) else {
            continue;
        };
        let Some(transform) = buffer.newest_transform(network_id) else {
            continue;
        };
        // `set_component` touches only the current `Transform`; the following present
        // write reseats `previous_transforms` before any render read, so leaving the
        // previous slot at the last delayed pose is harmless.
        let _ = registry.set_component(pawn, transform);
        // The present write also seated the mesh on the delayed capsule; put it
        // back on the live one so hit zones read the authoritative body.
        if let Some((radius, half_height)) = live_capsule(registry, pawn) {
            crate::sim::set_player_mesh_capsule_origin(registry, pawn, radius, half_height);
        }
    }
}

/// The pawn's live capsule `(radius, half_height)`.
fn live_capsule(registry: &EntityRegistry, pawn: EntityId) -> Option<(f32, f32)> {
    registry
        .get_component::<postretro_foundation::PlayerMovementComponent>(pawn)
        .ok()
        .map(|movement| (movement.capsule.radius, movement.capsule.half_height))
}

/// Sample each connected-client pawn's buffer at the delayed fractional target and write
/// the resulting pose via `set_presentation_transform`. Call once per host render frame,
/// AFTER snapshot serialization (which must read the authoritative pose) and BEFORE the
/// render collectors read entities.
///
/// `current_tick` is the host's authoritative tick after the fixed-tick loop, i.e. one
/// past the newest recorded sample; `alpha` is the render sub-tick accumulator fraction.
pub fn present_client_pawns(
    buffer: &RemoteInterpolationBuffer,
    owners: &MovementOwners,
    allocator: &NetworkIdAllocator,
    registry: &mut EntityRegistry,
    current_tick: u32,
    alpha: f32,
) {
    // Coupling guard: the delayed target must land inside the samples the buffer still
    // holds, or it silently slides into `RemoteInterpolationBuffer`'s hold-oldest/
    // extrapolate branch instead of interpolating between two authoritative samples —
    // defeating this module's whole point. That requires `PRESENTATION_DELAY_TICKS + 1`
    // (delay plus the in-flight tick) to stay below the buffer's per-entity cap. The cap
    // (`MAX_SAMPLES_PER_ENTITY` in `netcode::interpolation`) is private to that module, so
    // it is duplicated here as a literal; keep the two in sync. This guards the "Fix B
    // host clock source" open question against silently raising the delay past the cap.
    debug_assert!(
        (PRESENTATION_DELAY_TICKS as usize) + 1 < 16,
        "PRESENTATION_DELAY_TICKS ({PRESENTATION_DELAY_TICKS}) + 1 must stay below \
         MAX_SAMPLES_PER_ENTITY (16, netcode::interpolation) or the delayed presentation \
         target slides into the hold-oldest/extrapolate branch"
    );
    let target = presentation_target_tick(current_tick, alpha, PRESENTATION_DELAY_TICKS);
    for (pawn, _client_id) in owners.iter() {
        let Some(network_id) = allocator.network_id_for_entity(pawn) else {
            continue;
        };
        let Some(mut pose) = buffer.presented_pose(network_id, target) else {
            continue;
        };
        let placed_on = rebase_on_presented_mover(buffer, registry, &mut pose, alpha);
        // Leaving, landing on or changing decks eases from where the pawn was
        // drawn last frame, so it never steps.
        pose.transform = buffer.rider_handoffs.borrow_mut().present(
            network_id,
            pose.transform,
            placed_on,
            target,
            pose.source == crate::interpolation::PoseSource::TeleportCut,
        );
        let _ = registry.set_presentation_transform(pawn, pose.transform);
        // The drawn transform is the delayed capsule centre, so the feet-authored
        // mesh drops by the delayed sample's capsule, not the live one: across a
        // crouch the two differ for the presentation delay.
        if let Some((radius, half_height)) = live_capsule(registry, pawn) {
            crate::sim::set_player_mesh_capsule_origin(
                registry,
                pawn,
                radius,
                pose.capsule_half_height.unwrap_or(half_height),
            );
        }
        present_avatar_pose_inputs(registry, pawn, &pose);
    }
}

/// Re-probe each connected-client pawn's feet from the transform it is drawn at.
/// Call right after [`present_client_pawns`], which wrote the delayed presented pose
/// into the registry; the fixed tick probed from the live pose, which leads it and
/// sits at the arrival while the body is still drawn at a teleport's source. A pawn
/// with no buffered sample keeps its live pose, which is then also what is drawn.
/// `mover_poses` are the movers as this frame draws them, the poses a riding
/// pawn is placed on, so its feet plant on the drawn deck.
/// `anim_time` is the render frame's animation clock the body is posed at.
pub fn probe_presented_client_pawn_feet(
    owners: &MovementOwners,
    registry: &mut EntityRegistry,
    collision_world: &CollisionWorld,
    mover_colliders: &[MoverCollider],
    mover_poses: &dyn MoverPoseSource,
    hit_zone_store: &HitZoneStore,
    anim_time: f64,
) {
    for (pawn, _client_id) in owners.iter() {
        let Ok(&transform) = registry.get_component::<Transform>(pawn) else {
            continue;
        };
        crate::sim::update_foot_ground_probes_for(
            registry,
            pawn,
            transform,
            collision_world,
            mover_colliders,
            mover_poses,
            hit_zone_store,
            anim_time,
        );
    }
}

/// Rewrite the avatar's aim and heading from the presented sample. The fixed tick's
/// pose pass reads the live command aim and velocity, which lead the delayed pose
/// and would turn the body at the source before a teleport's cut reaches it. The
/// pawn's transform yaw is its aim, and travel heading comes from the sample's
/// player velocity, as a connected client presents a remote player. The sample is
/// classified forward or backward against the tick's stored direction without
/// overwriting it: the fixed tick owns that memory and the state it selects.
fn present_avatar_pose_inputs(registry: &mut EntityRegistry, pawn: EntityId, pose: &PresentedPose) {
    let (aim_yaw, _, _) = pose.transform.rotation.to_euler(glam::EulerRot::YXZ);
    if !aim_yaw.is_finite() {
        return;
    }
    if let Ok(ComponentValue::Mesh(mesh)) =
        registry.get_component_value_mut(pawn, ComponentKind::Mesh)
        && let Some(inputs) = mesh.pose_inputs.as_mut()
    {
        let stored = mesh
            .animation
            .as_ref()
            .map(|animation| animation.locomotion_direction)
            .unwrap_or_default();
        let heading_yaw = pose
            .intrinsic_velocity
            .filter(|velocity| velocity.is_finite())
            .map_or(aim_yaw, |velocity| {
                let direction =
                    crate::sim::classify_locomotion_direction(velocity, aim_yaw, stored);
                crate::sim::player_travel_heading_yaw(velocity, direction, aim_yaw)
            });
        inputs.aim_yaw = aim_yaw;
        inputs.heading_yaw = heading_yaw;
        if pose.aim_pitch.is_finite() {
            inputs.aim_pitch = pose.aim_pitch;
        }
    }
}

/// The fractional server-tick render target. `current_tick` is one past the newest
/// recorded authoritative tick, so the newest sample sits at `current_tick - 1`; the
/// target trails it by `delay_ticks` and is advanced by the render sub-tick `alpha`,
/// producing a value that sweeps smoothly between two authoritative samples across the
/// render frames of one fixed tick. Not wrap-aware, matching the client's f64 render
/// target (`ClientTimeSync::estimated_server_tick`): the u32 tick wraps only after ~2.3
/// years of continuous play.
#[must_use]
pub(crate) fn presentation_target_tick(current_tick: u32, alpha: f32, delay_ticks: u32) -> f64 {
    f64::from(current_tick) - 1.0 - f64::from(delay_ticks) + f64::from(alpha)
}

/// The host time a connected-client pawn presents at on the host seat this frame,
/// as the post-increment tick of the end-of-tick state it shows, one below the
/// stamp a snapshot of that state carries
/// ([`crate::stamp_of_host_presented_tick`]). [`present_client_pawns`] samples at
/// [`presentation_target_tick`], but [`record_client_pawn_poses`] labels each
/// end-of-tick pose with the tick's pre-increment number, so the same instant is
/// one tick later here.
/// Presentation state stamped by host time (ghost-link history) reads at this value
/// so it presents with the pose it describes (`networking.md` §Host-side remote-pawn
/// presentation).
#[must_use]
pub fn presented_client_pawn_host_tick(current_tick: u32, alpha: f32) -> f64 {
    presentation_target_tick(current_tick, alpha, PRESENTATION_DELAY_TICKS) + 1.0
}

/// The host time whose state `pawn`'s presented pose shows on the host seat this
/// frame: [`presented_client_pawn_host_tick`], except that a blend shows its
/// leading sample and a pose held on the near side of a teleport cut shows no
/// state of the cut's own tick. Link state read at this value presents an arm
/// sent with a seamless swap on the cut frame.
/// `None` for a pawn with no recorded sample.
#[must_use]
pub fn presented_client_pawn_state_tick(
    buffer: &RemoteInterpolationBuffer,
    allocator: &NetworkIdAllocator,
    pawn: EntityId,
    current_tick: u32,
    alpha: f32,
) -> Option<f64> {
    let network_id = allocator.network_id_for_entity(pawn)?;
    let target = presentation_target_tick(current_tick, alpha, PRESENTATION_DELAY_TICKS);
    buffer
        .presented_pose(network_id, target)
        .map(|pose| pose.state_tick + 1.0)
}

/// The pose `pawn` presents at on the host seat this frame: what
/// [`present_client_pawns`] writes for it, readable before that write (the
/// audio stage judges ghost voices ahead of it). `None` for a pawn with no
/// recorded sample, which presents its live pose.
#[must_use]
pub fn presented_client_pawn_transform(
    buffer: &RemoteInterpolationBuffer,
    allocator: &NetworkIdAllocator,
    registry: &EntityRegistry,
    pawn: EntityId,
    current_tick: u32,
    alpha: f32,
) -> Option<Transform> {
    let network_id = allocator.network_id_for_entity(pawn)?;
    let target = presentation_target_tick(current_tick, alpha, PRESENTATION_DELAY_TICKS);
    let mut pose = buffer.presented_pose(network_id, target)?;
    rebase_on_presented_mover(buffer, registry, &mut pose, alpha);
    Some(
        buffer
            .rider_handoffs
            .borrow()
            .peek(network_id, pose.transform),
    )
}

/// Place a delayed client-pawn pose whose bracketing samples stand on one
/// mover through that mover's presented pose at `alpha`, turning its legs with
/// it (`crate::rider_rebase`). Any other pose is left as sampled. Returns the
/// mover it was placed on.
fn rebase_on_presented_mover(
    buffer: &RemoteInterpolationBuffer,
    registry: &EntityRegistry,
    pose: &mut PresentedPose,
    alpha: f32,
) -> Option<u32> {
    let rebased = pose.rider_bracket.and_then(|bracket| {
        crate::rider_rebase::rebase_rider(
            &bracket,
            &pose.transform,
            |mover_id, tick| buffer.host_mover_poses.pose_at(mover_id, tick),
            |mover_id| {
                let mover = buffer.host_mover_poses.entity(mover_id)?;
                crate::rider_rebase::presented_entity_mover(registry, mover, alpha)
            },
        )
    })?;
    pose.transform = rebased.transform;
    pose.intrinsic_velocity = pose
        .intrinsic_velocity
        .map(|velocity| rebased.turn(velocity));
    Some(rebased.mover_id)
}

#[cfg(test)]
#[path = "host_presentation_discontinuity_tests.rs"]
mod discontinuity_tests;

#[cfg(test)]
#[path = "host_presentation_rider_tests.rs"]
mod rider_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec3};
    use postretro_entities::EntityId;
    use postretro_entities::components::mesh::LocomotionDirection;
    use postretro_net::wire::NetworkId;

    const POS_EPS: f32 = 1e-4;

    fn pose_at(x: f32, yaw: f32) -> Transform {
        Transform {
            position: Vec3::new(x, 0.0, 0.0),
            rotation: Quat::from_rotation_y(yaw),
            scale: Vec3::ONE,
        }
    }

    #[test]
    fn host_avatar_heading_folds_a_delayed_backpedal_against_the_stored_direction() {
        use postretro_foundation::PoseInputs;
        use std::f32::consts::FRAC_PI_2;

        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(pose_at(0.0, 0.0));
        let mut mesh = MeshComponent::animated(
            "avatar".into(),
            postretro_entities::components::mesh::MeshAnimation::new(
                Default::default(),
                "idle".into(),
            ),
        );
        mesh.pose_inputs = Some(PoseInputs::default());
        registry.set_component(pawn, mesh).unwrap();
        let present = |registry: &mut EntityRegistry, velocity: Vec3| {
            let pose = PresentedPose {
                rider_bracket: None,
                state_tick: 0.0,
                transform: pose_at(0.0, 0.0),
                source: crate::interpolation::PoseSource::Interpolated,
                holds_newest: false,
                speed_xz: velocity.length(),
                horizontal_velocity: velocity,
                intrinsic_velocity: Some(velocity),
                stance: crate::sim::LocomotionStance::default(),
                capsule_half_height: None,
                eye_height: None,
                aim_pitch: 0.0,
            };
            present_avatar_pose_inputs(registry, pawn, &pose);
            registry
                .get_component::<MeshComponent>(pawn)
                .unwrap()
                .pose_inputs
                .unwrap()
                .heading_yaw
        };

        // +Z travel against a -Z aim: the legs face aim.
        assert!(present(&mut registry, Vec3::Z * 5.0).abs() < 1.0e-5);
        // A 90° strafe takes the fixed tick's stored direction: forward faces
        // travel, a stored backpedal folds it. Presenting never rewrites memory.
        assert!((present(&mut registry, Vec3::X * 5.0) + FRAC_PI_2).abs() < 1.0e-5);
        let mut mesh = registry
            .get_component::<MeshComponent>(pawn)
            .unwrap()
            .clone();
        mesh.animation.as_mut().unwrap().locomotion_direction = LocomotionDirection::Backward;
        registry.set_component(pawn, mesh).unwrap();
        assert!((present(&mut registry, Vec3::X * 5.0) - FRAC_PI_2).abs() < 1.0e-5);
        assert_eq!(
            registry
                .get_component::<MeshComponent>(pawn)
                .unwrap()
                .animation
                .as_ref()
                .unwrap()
                .locomotion_direction,
            LocomotionDirection::Backward
        );
    }

    /// Spawn a registered, owned client pawn at `pose` and return its ids.
    fn spawn_owned_pawn(
        registry: &mut EntityRegistry,
        owners: &mut MovementOwners,
        allocator: &mut NetworkIdAllocator,
        client_id: u64,
        pose: Transform,
    ) -> (EntityId, NetworkId) {
        let pawn = registry.spawn(pose);
        owners.set(pawn, client_id);
        let network_id = allocator.stamp(pawn);
        (pawn, network_id)
    }

    // Regression: a crouched client pawn vanished on the host seat. The delayed
    // body must hang from the delayed sample's capsule, and authoritative reads
    // after the restore from the live one, or the two differ across a crouch.
    #[test]
    fn host_seat_seats_the_delayed_body_on_the_delayed_capsule_and_restores_live() {
        let mut movement = crate::predict_reconcile_harness_test_fixtures::component();
        let (radius, standing) = (movement.capsule.radius, movement.capsule.half_height);
        let crouched = standing * 0.5;
        let at = |half_height: f32| Transform {
            position: Vec3::new(0.0, half_height + radius, 0.0),
            ..pose_at(0.0, 0.0)
        };
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::default();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::default();
        let (pawn, _) =
            spawn_owned_pawn(&mut registry, &mut owners, &mut allocator, 7, at(standing));
        registry
            .set_component(pawn, MeshComponent::stateless("avatar".to_string()))
            .unwrap();
        registry.set_component(pawn, movement.clone()).unwrap();
        for tick in 0..3 {
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                tick,
            );
        }
        // Tick 3 crouches with the feet planted.
        movement.capsule.half_height = crouched;
        registry.set_component(pawn, movement).unwrap();
        registry.set_component(pawn, at(crouched)).unwrap();
        record_client_pawn_poses(
            &mut buffer,
            &owners,
            &allocator,
            &registry,
            &MoverTickStateTable::default(),
            3,
        );
        let feet = |registry: &EntityRegistry| {
            let position = registry.get_component::<Transform>(pawn).unwrap().position;
            let offset = registry
                .get_component::<MeshComponent>(pawn)
                .unwrap()
                .origin_offset;
            (position + offset).y
        };

        // The delayed target still draws a standing sample.
        present_client_pawns(&buffer, &owners, &allocator, &mut registry, 4, 0.5);
        assert!(
            feet(&registry).abs() < POS_EPS,
            "delayed standing: {}",
            feet(&registry)
        );
        // Blending into the crouch (target 2.5): the half-height blends with the
        // centre, so the sole holds.
        present_client_pawns(&buffer, &owners, &allocator, &mut registry, 5, 0.5);
        assert!(
            feet(&registry).abs() < POS_EPS,
            "crouching: {}",
            feet(&registry)
        );
        // The newest sample is the crouch.
        present_client_pawns(&buffer, &owners, &allocator, &mut registry, 6, 0.0);
        assert!(
            feet(&registry).abs() < POS_EPS,
            "delayed crouch: {}",
            feet(&registry)
        );
        present_client_pawns(&buffer, &owners, &allocator, &mut registry, 4, 0.5);
        restore_client_pawn_authoritative_poses(&buffer, &owners, &allocator, &mut registry);
        assert!(
            feet(&registry).abs() < POS_EPS,
            "live crouch: {}",
            feet(&registry)
        );
    }

    #[test]
    fn presentation_target_trails_newest_recorded_tick_by_the_delay() {
        // current_tick = 103 => newest recorded sample is tick 102. Delay 2, alpha 0 =>
        // target 100 (two ticks behind newest). Alpha sweeps the target toward 101.
        assert!((presentation_target_tick(103, 0.0, 2) - 100.0).abs() < 1e-9);
        assert!((presentation_target_tick(103, 0.5, 2) - 100.5).abs() < 1e-9);
        assert!((presentation_target_tick(103, 1.0, 2) - 101.0).abs() < 1e-9);
    }

    // The host seat hears each change: each recorded tick is one sample, so draining
    // after each tick's record reports every generation change (a wrap included)
    // once, at that sample's authoritative arrival, while the delayed presentation
    // still shows the source. The first sample reports nothing.
    #[test]
    fn teleport_host_observer_reports_each_tick_change_at_its_authoritative_sample() {
        use postretro_foundation::PlayerMovementComponent;
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::default();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::default();
        let (pawn, _) = spawn_owned_pawn(
            &mut registry,
            &mut owners,
            &mut allocator,
            7,
            pose_at(0.0, 0.0),
        );
        registry
            .set_component(
                pawn,
                crate::predict_reconcile_harness_test_fixtures::component(),
            )
            .unwrap();
        record_client_pawn_poses(
            &mut buffer,
            &owners,
            &allocator,
            &registry,
            &MoverTickStateTable::default(),
            0,
        );
        assert!(take_client_pawn_teleports(&mut buffer, &owners, &allocator).is_empty());
        for (tick, generation, last, x) in [(1, 255, 0, 100.0), (2, 0, 1, 200.0)] {
            let mut movement = registry
                .get_component::<PlayerMovementComponent>(pawn)
                .unwrap()
                .clone();
            movement.teleport.generation = generation;
            movement.teleport.last_teleporter = last;
            registry.set_component(pawn, movement).unwrap();
            registry.set_component(pawn, pose_at(x, 0.5)).unwrap();
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                tick,
            );
            let cues = take_client_pawn_teleports(&mut buffer, &owners, &allocator);
            assert_eq!(cues.len(), 1, "tick {tick}: one change, one cue");
            assert_eq!(cues[0].entity_id, pawn);
            assert_eq!(cues[0].generation, generation);
            assert_eq!(cues[0].last_teleporter, last);
            assert!((cues[0].arrival.x - x).abs() < 1.0e-6);
        }
        // Host delay still displays the source, while cues reported the accepted
        // authoritative arrival samples. No entity anchor can substitute for them.
        present_client_pawns(&buffer, &owners, &allocator, &mut registry, 3, 0.5);
        assert!(
            registry
                .get_component::<Transform>(pawn)
                .unwrap()
                .position
                .length()
                < 1.0e-6
        );
        assert!(take_client_pawn_teleports(&mut buffer, &owners, &allocator).is_empty());
        restore_client_pawn_authoritative_poses(&buffer, &owners, &allocator, &mut registry);
        assert!(
            (registry
                .get_component::<Transform>(pawn)
                .unwrap()
                .position
                .x
                - 200.0)
                .abs()
                < 1.0e-6
        );
    }

    // On the host seat the avatar's aim, body heading and pitch come
    // from the same delayed sample as its pose. The fixed tick's pose pass writes
    // the live, already-rotated aim and travel heading; while the delayed pose
    // still shows the source, the avatar keeps the source's facing and heading,
    // and turns only once the presentation reaches the arrival side of the cut.
    #[test]
    fn teleport_host_avatar_aim_and_heading_stay_on_the_presented_side_of_the_cut() {
        use postretro_entities::components::mesh::MeshComponent;
        use postretro_foundation::{PlayerMovementComponent, PoseInputs};
        use std::f32::consts::FRAC_PI_2;
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::new();
        let (pawn, _) = spawn_owned_pawn(
            &mut registry,
            &mut owners,
            &mut allocator,
            7,
            pose_at(0.0, 0.0),
        );
        registry
            .set_component(
                pawn,
                crate::predict_reconcile_harness_test_fixtures::component(),
            )
            .unwrap();
        let mut mesh = MeshComponent::stateless("avatar".into());
        mesh.pose_inputs = Some(PoseInputs::default());
        registry.set_component(pawn, mesh).unwrap();
        // One authoritative tick: pose, movement, and the pose pass's live inputs.
        let tick = |registry: &mut EntityRegistry, x: f32, yaw: f32, generation: u8| {
            let travel = Quat::from_rotation_y(yaw) * Vec3::NEG_Z * 6.0;
            let mut movement = registry
                .get_component::<PlayerMovementComponent>(pawn)
                .unwrap()
                .clone();
            movement.velocity = travel;
            movement.teleport.generation = generation;
            movement.teleport.last_teleporter = 0;
            registry.set_component(pawn, movement).unwrap();
            registry.set_component(pawn, pose_at(x, yaw)).unwrap();
            let mut mesh = registry
                .get_component::<MeshComponent>(pawn)
                .unwrap()
                .clone();
            mesh.pose_inputs = Some(PoseInputs {
                aim_pitch: 0.1 * f32::from(generation + 1),
                aim_yaw: yaw,
                heading_yaw: crate::sim::player_travel_heading_yaw(
                    travel,
                    LocomotionDirection::Forward,
                    yaw,
                ),
                ..PoseInputs::default()
            });
            registry.set_component(pawn, mesh).unwrap();
        };
        // Facing -Z and walking forward at the source, then a quarter-turn teleport.
        for t in 0..4u32 {
            tick(&mut registry, t as f32 * 0.1, 0.0, 0);
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                t,
            );
        }
        tick(&mut registry, 100.0, FRAC_PI_2, 1);
        record_client_pawn_poses(
            &mut buffer,
            &owners,
            &allocator,
            &registry,
            &MoverTickStateTable::default(),
            4,
        );
        let inputs = |registry: &EntityRegistry| {
            registry
                .get_component::<MeshComponent>(pawn)
                .unwrap()
                .pose_inputs
                .unwrap()
        };
        let source_heading =
            crate::sim::player_travel_heading_yaw(Vec3::NEG_Z, LocomotionDirection::Forward, 0.0);
        let arrival_heading = crate::sim::player_travel_heading_yaw(
            Quat::from_rotation_y(FRAC_PI_2) * Vec3::NEG_Z,
            LocomotionDirection::Forward,
            0.0,
        );
        // current_tick 5: the delayed target spans ticks 2..3, still the source.
        for alpha in [0.0, 0.5, 0.99] {
            present_client_pawns(&buffer, &owners, &allocator, &mut registry, 5, alpha);
            assert!(
                registry
                    .get_component::<Transform>(pawn)
                    .unwrap()
                    .position
                    .x
                    < 1.0
            );
            let shown = inputs(&registry);
            assert!(
                shown.aim_yaw.abs() < 1.0e-5,
                "aim turned at the source: {}",
                shown.aim_yaw
            );
            assert!((shown.heading_yaw - source_heading).abs() < 1.0e-5);
            assert!((shown.aim_pitch - 0.1).abs() < 1.0e-5);
        }
        // Two ticks later the delayed target reaches the arrival sample.
        for t in 5..7u32 {
            tick(&mut registry, 100.0, FRAC_PI_2, 1);
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                t,
            );
        }
        present_client_pawns(&buffer, &owners, &allocator, &mut registry, 7, 0.0);
        assert!(
            (registry
                .get_component::<Transform>(pawn)
                .unwrap()
                .position
                .x
                - 100.0)
                .abs()
                < 1.0e-4
        );
        let shown = inputs(&registry);
        assert!((shown.aim_yaw - FRAC_PI_2).abs() < 1.0e-5);
        assert!((shown.heading_yaw - arrival_heading).abs() < 1.0e-5);
        assert!((shown.aim_pitch - 0.2).abs() < 1.0e-5);
    }

    #[test]
    fn record_then_present_interpolates_between_bracketing_authoritative_ticks() {
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::new();
        let (pawn, _network_id) = spawn_owned_pawn(
            &mut registry,
            &mut owners,
            &mut allocator,
            7,
            pose_at(0.0, 0.0),
        );

        // Record a straight line of authoritative poses across ticks 100..=104: the pawn
        // walks +2 units/tick and turns +0.1 rad/tick. Each record stamps the pre-advance
        // tick, so we set the registry pose then record it, mirroring the tick-loop order.
        for tick in 100..=104u32 {
            let x = (tick - 100) as f32 * 2.0;
            let yaw = (tick - 100) as f32 * 0.1;
            registry.set_component(pawn, pose_at(x, yaw)).unwrap();
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                tick,
            );
        }

        // current_tick = 105 (one past the newest recorded tick 104), delay 2, alpha 0.5:
        // target = 105 - 1 - 2 + 0.5 = 102.5, halfway between ticks 102 (x=4) and 103 (x=6).
        present_client_pawns(&buffer, &owners, &allocator, &mut registry, 105, 0.5);
        let presented = *registry.get_component::<Transform>(pawn).unwrap();
        assert!(
            (presented.position.x - 5.0).abs() < POS_EPS,
            "expected midpoint x 5.0, got {}",
            presented.position.x
        );
        // Rotation slerps halfway between yaw 0.2 and 0.3 -> ~0.25 rad.
        let yaw = presented.rotation.to_euler(glam::EulerRot::YXZ).0;
        assert!((yaw - 0.25).abs() < 1e-3, "expected yaw ~0.25, got {yaw}");

        // set_presentation_transform seeds previous == current, so the render blend
        // reproduces the sampled pose at ANY alpha (no re-blend by the sim sub-tick).
        let blended = registry
            .interpolated_transform(pawn, 0.0)
            .expect("pawn has a transform");
        assert!((blended.position.x - presented.position.x).abs() < POS_EPS);
    }

    // Ghost-link history stamps a tick's end state with the post-increment tick, one
    // below a snapshot's stamp; the host-seat buffer labels the same pose
    // pre-increment. The reported host tick must name the post-increment tick of the
    // pose actually presented.
    #[test]
    fn presented_client_pawn_host_tick_names_the_post_increment_tick_of_the_presented_pose() {
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::new();
        let (pawn, _) = spawn_owned_pawn(
            &mut registry,
            &mut owners,
            &mut allocator,
            7,
            pose_at(0.0, 0.0),
        );
        let mut tick = 100u32;
        let mut snapshot_due = false;
        for _ in 0..5 {
            // The pose at the end of this tick, encoded as the counter reads once the
            // tick completes.
            let completed = tick + 1;
            registry
                .set_component(pawn, pose_at(completed as f32, 0.0))
                .unwrap();
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                tick,
            );
            crate::host::complete_host_fixed_tick(&mut tick, &mut snapshot_due);
        }
        for alpha in [0.0, 0.25, 0.5, 0.9] {
            present_client_pawns(&buffer, &owners, &allocator, &mut registry, tick, alpha);
            let presented = registry
                .get_component::<Transform>(pawn)
                .unwrap()
                .position
                .x;
            let reported = presented_client_pawn_host_tick(tick, alpha);
            assert!(
                (f64::from(presented) - reported).abs() < 1e-3,
                "alpha {alpha}: presented {presented}, reported {reported}"
            );
        }
    }

    // The host's presentation of a client pawn stamps a ghost-link arm applied
    // on the tick that pawn swaps copies with that tick's end. The pose stamp
    // keeps it hidden while the delayed pose still holds the source side of
    // the cut, and shows it from the first frame drawing the arrival; the lane
    // clock alone (`presented_client_pawn_host_tick`) would show it one tick
    // early.
    #[test]
    fn presented_client_pawn_state_tick_hides_a_cut_ticks_state_until_the_cut_presents() {
        use postretro_foundation::PlayerMovementComponent;
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::new();
        let (pawn, _) = spawn_owned_pawn(
            &mut registry,
            &mut owners,
            &mut allocator,
            7,
            pose_at(0.0, 0.0),
        );
        registry
            .set_component(
                pawn,
                crate::predict_reconcile_harness_test_fixtures::component(),
            )
            .unwrap();
        let mut tick = 100u32;
        let mut snapshot_due = false;
        // The swap happens during the tick labelled 103: its end state, the
        // arrival and any arm applied with it, carries stamp 104.
        let swap_tick = 103;
        for _ in 0..6 {
            if tick == swap_tick {
                let mut movement = registry
                    .get_component::<PlayerMovementComponent>(pawn)
                    .unwrap()
                    .clone();
                movement.teleport.generation = 1;
                registry.set_component(pawn, movement).unwrap();
            }
            let x = if tick >= swap_tick { 100.0 } else { 0.0 };
            registry.set_component(pawn, pose_at(x, 0.0)).unwrap();
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                tick,
            );
            crate::host::complete_host_fixed_tick(&mut tick, &mut snapshot_due);
        }
        let swap_stamp = f64::from(swap_tick + 1);
        let mut saw_source = false;
        let mut saw_arrival = false;
        for current_tick in [104, 105, 106] {
            for alpha in [0.0, 0.25, 0.5, 0.75, 0.99] {
                present_client_pawns(
                    &buffer,
                    &owners,
                    &allocator,
                    &mut registry,
                    current_tick,
                    alpha,
                );
                let x = registry
                    .get_component::<Transform>(pawn)
                    .unwrap()
                    .position
                    .x;
                let stamp = presented_client_pawn_state_tick(
                    &buffer,
                    &allocator,
                    pawn,
                    current_tick,
                    alpha,
                )
                .unwrap();
                if x < 1.0 {
                    saw_source = true;
                    assert!(
                        stamp.ceil() < swap_stamp,
                        "{current_tick}+{alpha}: the source side shows no cut-tick state ({stamp})"
                    );
                } else {
                    saw_arrival = true;
                    assert!(
                        stamp.ceil() >= swap_stamp,
                        "{current_tick}+{alpha}: the arrival shows the cut tick's state ({stamp})"
                    );
                }
                // Never further behind the lane clock than one tick.
                let lane = presented_client_pawn_host_tick(current_tick, alpha);
                assert!(stamp >= lane - 1.0 && stamp <= lane.ceil() + 1.0);
            }
        }
        assert!(saw_source && saw_arrival, "fixture spans the cut");
        let lane_alone_shows_early = [104, 105].iter().any(|&current_tick| {
            [0.25, 0.5, 0.75].iter().any(|&alpha| {
                present_client_pawns(
                    &buffer,
                    &owners,
                    &allocator,
                    &mut registry,
                    current_tick,
                    alpha,
                );
                let x = registry
                    .get_component::<Transform>(pawn)
                    .unwrap()
                    .position
                    .x;
                x < 1.0 && presented_client_pawn_host_tick(current_tick, alpha).ceil() >= swap_stamp
            })
        });
        assert!(
            lane_alone_shows_early,
            "fixture: ceil of the lane clock alone would present the cut tick's state early"
        );
    }

    #[test]
    fn present_varies_smoothly_per_render_frame_within_one_fixed_tick() {
        // The core Fix B requirement: at high render rate, sampling at a fractional target
        // must move the presented pose EVERY render frame, not step once per 60 Hz tick.
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::new();
        let (pawn, _network_id) = spawn_owned_pawn(
            &mut registry,
            &mut owners,
            &mut allocator,
            7,
            pose_at(0.0, 0.0),
        );
        for tick in 100..=104u32 {
            let x = (tick - 100) as f32 * 2.0;
            registry.set_component(pawn, pose_at(x, 0.0)).unwrap();
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                tick,
            );
        }

        // Four render frames at the same fixed tick (current_tick constant), alpha rising:
        // the presented x must be strictly increasing across the frames.
        let mut last_x = f32::NEG_INFINITY;
        for step in 0..4u32 {
            let alpha = step as f32 / 4.0;
            present_client_pawns(&buffer, &owners, &allocator, &mut registry, 105, alpha);
            let x = registry
                .get_component::<Transform>(pawn)
                .unwrap()
                .position
                .x;
            assert!(
                x > last_x,
                "presented x must advance per render frame: step {step} x {x} !> {last_x}"
            );
            last_x = x;
        }
    }

    #[test]
    fn restore_rewrites_authoritative_pose_after_a_presentation_write() {
        // Restore must put the authoritative pose back so the next tick's movement and the
        // snapshot serialization never read the delayed presentation pose.
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::new();
        let (pawn, _network_id) = spawn_owned_pawn(
            &mut registry,
            &mut owners,
            &mut allocator,
            7,
            pose_at(0.0, 0.0),
        );
        for tick in 100..=104u32 {
            let x = (tick - 100) as f32 * 2.0;
            registry.set_component(pawn, pose_at(x, 0.0)).unwrap();
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                tick,
            );
        }
        // Authoritative newest is tick 104 -> x = 8.0. A present writes a delayed pose.
        present_client_pawns(&buffer, &owners, &allocator, &mut registry, 105, 0.0);
        assert!(
            (registry
                .get_component::<Transform>(pawn)
                .unwrap()
                .position
                .x
                - 8.0)
                .abs()
                > 1.0,
            "the present write left a clearly delayed pose"
        );

        restore_client_pawn_authoritative_poses(&buffer, &owners, &allocator, &mut registry);
        assert!(
            (registry
                .get_component::<Transform>(pawn)
                .unwrap()
                .position
                .x
                - 8.0)
                .abs()
                < POS_EPS,
            "restore rewrites the newest authoritative pose (x = 8.0)"
        );
    }

    #[test]
    fn only_owned_pawns_are_recorded_and_presented() {
        // Gating: the path keys off MovementOwners. A pawn the host does not treat as a
        // connected-client pawn (not in owners) — e.g. the host's own pawn — is neither
        // buffered nor overwritten, even though it has an allocated NetworkId.
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::new();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::new();

        let (client_pawn, client_net) = spawn_owned_pawn(
            &mut registry,
            &mut owners,
            &mut allocator,
            7,
            pose_at(0.0, 0.0),
        );
        // Host's own pawn: registered/stamped for outbound replication, but NOT an owner.
        let host_pawn = registry.spawn(pose_at(50.0, 0.0));
        let host_net = allocator.stamp(host_pawn);

        for tick in 100..=104u32 {
            let x = (tick - 100) as f32 * 2.0;
            registry
                .set_component(client_pawn, pose_at(x, 0.0))
                .unwrap();
            // Move the host pawn too; it must never be recorded.
            registry
                .set_component(host_pawn, pose_at(50.0 + x, 0.0))
                .unwrap();
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                tick,
            );
        }

        assert_eq!(
            buffer.sample_count(client_net),
            5,
            "client pawn is buffered"
        );
        assert_eq!(
            buffer.sample_count(host_net),
            0,
            "host pawn is never buffered"
        );

        // Present must not touch the host pawn's live pose (x = 58.0 after the loop).
        present_client_pawns(&buffer, &owners, &allocator, &mut registry, 105, 0.0);
        assert!(
            (registry
                .get_component::<Transform>(host_pawn)
                .unwrap()
                .position
                .x
                - 58.0)
                .abs()
                < POS_EPS,
            "the host's own pawn keeps its live pose"
        );
    }

    // Review round 2: the fixed tick probes feet from the live pose, which is at
    // the arrival while the host seat still draws the pawn at the source. The
    // re-probe after present must plant the feet on the floor the body is drawn
    // over: the source floor (contact -1.0), not the arrival's (-0.8).
    #[test]
    fn teleport_host_seat_foot_probes_follow_presented_source_not_live_arrival() {
        use crate::collision::CollisionWorld;
        use crate::kinematic_mover::MoverTickStateTable;
        use crate::scripting_systems::hit_zones::{HitZoneStore, ModelHitZones};
        use postretro_foundation::PlayerMovementComponent;
        use postretro_model::pose_modifier::{JointMask, LegChain, PoseModifierStack};
        use postretro_model::skeleton::{Joint, RestLocal, Skeleton};
        use std::collections::HashMap;
        use std::sync::Arc;

        // Source floor at y=0 around x=0; arrival floor at y=5 around x=100.
        let patch = |x: f32, y: f32| {
            [(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)]
                .map(|(dx, dz)| Vec3::new(x + dx, y, dz))
        };
        let points = [patch(0.0, 0.0), patch(100.0, 5.0)].concat();
        let world = CollisionWorld::from_triangles_for_test(
            points,
            vec![[0, 2, 1], [0, 3, 2], [4, 6, 5], [4, 7, 6]],
        );
        // One leg: a stateless root with its foot joint resting at model (0,-0.7,0).
        let joint = |parent, translation| Joint {
            parent,
            inverse_bind: glam::Mat4::IDENTITY.to_cols_array_2d(),
            rest_local: RestLocal {
                translation,
                ..RestLocal::default()
            },
        };
        let mut chain_mask = JointMask::new();
        assert!(chain_mask.insert(0) && chain_mask.insert(1));
        let mut store = HitZoneStore::new();
        store.insert_for_test(
            postretro_model::ModelHandle::from("legwalker".to_string()),
            ModelHitZones::for_test(
                Arc::new(Skeleton {
                    joints: vec![
                        joint(None, Vec3::ZERO),
                        joint(Some(0), Vec3::new(0.0, -0.7, 0.0)),
                    ],
                }),
                Arc::new(Vec::new()),
                vec![None, None],
                HashMap::new(),
                None,
                vec![LegChain {
                    chain_mask,
                    foot_joint: 1,
                }],
                Arc::new(PoseModifierStack::default()),
            ),
        );

        // Pawn transforms are capsule centres and the mesh hangs from the live
        // capsule's sole, so lift each centre by that distance to put the model
        // origin 1.0 above the source floor and 0.8 above the arrival's.
        let movement = crate::predict_reconcile_harness_test_fixtures::component();
        let sole = movement.capsule.half_height + movement.capsule.radius;
        let source = Transform {
            position: Vec3::new(0.0, 1.0 + sole, 0.0),
            ..pose_at(0.0, 0.0)
        };
        let arrival = Transform {
            position: Vec3::new(100.0, 5.8 + sole, 0.0),
            ..pose_at(0.0, 0.0)
        };
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::default();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::default();
        let (pawn, _) = spawn_owned_pawn(&mut registry, &mut owners, &mut allocator, 7, source);
        registry
            .set_component(pawn, MeshComponent::stateless("legwalker".to_string()))
            .unwrap();
        registry.set_component(pawn, movement).unwrap();
        for tick in 0..3 {
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                tick,
            );
        }
        // Tick 3 teleports: the live pose and generation move to the arrival.
        let mut movement = registry
            .get_component::<PlayerMovementComponent>(pawn)
            .unwrap()
            .clone();
        movement.teleport.generation = movement.teleport.generation.wrapping_add(1);
        registry.set_component(pawn, movement).unwrap();
        registry.set_component(pawn, arrival).unwrap();
        record_client_pawn_poses(
            &mut buffer,
            &owners,
            &allocator,
            &registry,
            &MoverTickStateTable::default(),
            3,
        );

        // The fixed tick's pose pass probes the live arrival pose.
        let movers = MoverTickStateTable::default();
        let empty = HashMap::new();
        crate::sim::update_presentation_pose_inputs(
            &mut registry,
            &world,
            &[],
            &movers,
            &store,
            0.0,
            crate::sim::PresentationPoseInputs {
                camera_aim: (0.0, 0.0),
                remote_player_aims: &HashMap::new(),
                remote_aim_pitches: &empty,
                remote_heading_yaws: &empty,
                remote_network_ids: &HashMap::new(),
                local_pawn_owns_direction: false,
                riders: crate::sim::RiderFeet::Skip,
                plants_feet: &|_| true,
            },
        );
        let foot = |registry: &EntityRegistry| {
            let inputs = registry
                .get_component::<MeshComponent>(pawn)
                .unwrap()
                .pose_inputs
                .unwrap();
            assert_eq!(inputs.foot_count, 1);
            assert!(inputs.feet[0].hit, "the foot finds ground");
            inputs.feet[0].contact_height
        };
        assert!(
            (foot(&registry) + 0.8).abs() < 1.0e-3,
            "live probe: arrival floor"
        );

        // Delayed presentation (target 1.5) still draws the source; the re-probe
        // follows it.
        present_client_pawns(&buffer, &owners, &allocator, &mut registry, 4, 0.5);
        let drawn = registry.get_component::<Transform>(pawn).unwrap().position;
        assert!(
            (drawn - source.position).length() < POS_EPS,
            "drawn at the source"
        );
        probe_presented_client_pawn_feet(
            &owners,
            &mut registry,
            &world,
            &[],
            &movers,
            &store,
            0.25,
        );
        let contact = foot(&registry);
        assert!(
            (contact + 1.0).abs() < 1.0e-3,
            "feet plant on the source floor under the drawn body, got {contact}"
        );
    }

    // Acceptance (pin R4): the fixed tick probes a connected client's player
    // body under the live travel heading; the host seat draws it from a delayed
    // sample whose heading had not yet turned. The re-probe after present must
    // plant the feet under the presented heading plus the body turn, so a step
    // under one foot reads the presented side, not the live one.
    #[test]
    fn host_seat_reprobe_plants_client_feet_under_the_presented_heading_plus_turn() {
        use crate::collision::CollisionWorld;
        use crate::kinematic_mover::MoverTickStateTable;
        use crate::scripting_systems::hit_zones::{HitZoneStore, ModelHitZones};
        use postretro_entities::components::mesh::{
            AnimationState, BodyFrame, InterruptPolicy, MeshAnimation,
        };
        use postretro_foundation::{PlayerMovementComponent, PoseInputs};
        use postretro_model::pose_modifier::{JointMask, LegChain, PoseModifierStack};
        use postretro_model::skeleton::{AnimationClip, Joint, RestLocal, Skeleton};
        use std::collections::HashMap;
        use std::sync::Arc;

        // Feet off the body's vertical axis: model +X is the left foot.
        const FOOT_L: Vec3 = Vec3::new(0.25, -0.7, 0.0);
        const FOOT_R: Vec3 = Vec3::new(-0.25, -0.7, 0.0);
        // Aim held through every tick; travel strafes a radian off it until the
        // newest tick, which runs straight down the aim.
        const AIM: f32 = 0.2;
        const STRAFE: f32 = AIM + 1.0;
        // Ground at y = 0 for x < STEP_X, STEP_HEIGHT beyond it.
        const STEP_X: f32 = -0.17;
        const STEP_HEIGHT: f32 = 0.2;
        // Model origin height above the low floor.
        const MODEL_Y: f32 = 1.0;

        let (mut points, mut triangles) = (Vec::new(), Vec::new());
        for (x0, x1, y) in [(-50.0, STEP_X, 0.0), (STEP_X, 50.0, STEP_HEIGHT)] {
            let base = points.len() as u32;
            points.extend([
                Vec3::new(x0, y, -50.0),
                Vec3::new(x1, y, -50.0),
                Vec3::new(x1, y, 50.0),
                Vec3::new(x0, y, 50.0),
            ]);
            triangles.extend([[base, base + 2, base + 1], [base, base + 3, base + 2]]);
        }
        let world = CollisionWorld::from_triangles_for_test(points, triangles);
        let step_ground = |x: f32| if x < STEP_X { 0.0 } else { STEP_HEIGHT };

        // Root plus two feet at rest; one clip with no tracks poses the rest.
        let joint = |parent, translation| Joint {
            parent,
            inverse_bind: glam::Mat4::IDENTITY.to_cols_array_2d(),
            rest_local: RestLocal {
                translation,
                ..RestLocal::default()
            },
        };
        let leg = |foot_joint: usize| {
            let mut chain_mask = JointMask::new();
            assert!(chain_mask.insert(0) && chain_mask.insert(foot_joint));
            LegChain {
                chain_mask,
                foot_joint,
            }
        };
        let mut store = HitZoneStore::new();
        store.insert_for_test(
            postretro_model::ModelHandle::from("two_legs".to_string()),
            ModelHitZones::for_test(
                Arc::new(Skeleton {
                    joints: vec![
                        joint(None, Vec3::ZERO),
                        joint(Some(0), FOOT_L),
                        joint(Some(0), FOOT_R),
                    ],
                }),
                Arc::new(vec![AnimationClip {
                    name: "idle".to_string(),
                    duration: 1.0,
                    joints: Vec::new(),
                    travel_speed: None,
                    events: Vec::new(),
                }]),
                vec![None, None, None],
                HashMap::new(),
                None,
                vec![leg(1), leg(2)],
                Arc::new(PoseModifierStack::default()),
            ),
        );

        let mut states = HashMap::new();
        states.insert(
            "idle".to_string(),
            AnimationState {
                clip: "idle".into(),
                looping: true,
                crossfade_ms: 0.0,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: Some(0),
                glow: None,
            },
        );
        let mut mesh =
            MeshComponent::animated("two_legs".into(), MeshAnimation::new(states, "idle".into()))
                .with_body_frame(BodyFrame::View);
        mesh.pose_inputs = Some(PoseInputs::default());

        // The capsule centre sits a sole above the model origin; the pose pass
        // seats the mesh there.
        let movement = crate::predict_reconcile_harness_test_fixtures::component();
        let sole = movement.capsule.half_height + movement.capsule.radius;
        let pose = Transform {
            position: Vec3::new(0.0, MODEL_Y + sole, 0.0),
            ..pose_at(0.0, AIM)
        };
        let mut registry = EntityRegistry::new();
        let mut owners = MovementOwners::default();
        let mut allocator = NetworkIdAllocator::new();
        let mut buffer = RemoteInterpolationBuffer::default();
        // The host's own pawn is the local one, so the client pawn takes the
        // remote-aim branch of the pose pass, as on a listen host.
        let host_pawn = registry.spawn(pose_at(20.0, 0.0));
        registry.set_component(host_pawn, movement.clone()).unwrap();
        registry.mark_local_player_pawn(host_pawn).unwrap();
        let (pawn, _) = spawn_owned_pawn(&mut registry, &mut owners, &mut allocator, 7, pose);
        registry.set_component(pawn, mesh).unwrap();
        registry.set_component(pawn, movement).unwrap();

        let travel = |yaw: f32| Quat::from_rotation_y(yaw) * Vec3::NEG_Z * 5.0;
        let set_velocity = |registry: &mut EntityRegistry, velocity: Vec3| {
            let mut movement = registry
                .get_component::<PlayerMovementComponent>(pawn)
                .unwrap()
                .clone();
            movement.velocity = velocity;
            registry.set_component(pawn, movement).unwrap();
        };
        // Ticks 0..=3 strafe; tick 4 turns travel onto the aim. Position and aim
        // hold, so only the heading separates the live and presented bodies.
        for tick in 0..4 {
            set_velocity(&mut registry, travel(STRAFE));
            record_client_pawn_poses(
                &mut buffer,
                &owners,
                &allocator,
                &registry,
                &MoverTickStateTable::default(),
                tick,
            );
        }
        set_velocity(&mut registry, travel(AIM));
        record_client_pawn_poses(
            &mut buffer,
            &owners,
            &allocator,
            &registry,
            &MoverTickStateTable::default(),
            4,
        );

        // The fixed tick's pose pass: live heading, live probes.
        let movers = MoverTickStateTable::default();
        let empty = HashMap::new();
        let remote_aims = HashMap::from([(pawn, (0.0, AIM))]);
        crate::sim::update_presentation_pose_inputs(
            &mut registry,
            &world,
            &[],
            &movers,
            &store,
            0.0,
            crate::sim::PresentationPoseInputs {
                camera_aim: (0.0, 0.0),
                remote_player_aims: &remote_aims,
                remote_aim_pitches: &empty,
                remote_heading_yaws: &empty,
                remote_network_ids: &HashMap::new(),
                local_pawn_owns_direction: false,
                riders: crate::sim::RiderFeet::Skip,
                plants_feet: &|_| true,
            },
        );
        let inputs = |registry: &EntityRegistry| {
            registry
                .get_component::<MeshComponent>(pawn)
                .unwrap()
                .pose_inputs
                .unwrap()
        };
        // Expected contact heights for the feet placed at `heading` plus the
        // body turn, at the pawn's model origin.
        let feet_under = |heading: f32| {
            let rotation = BodyFrame::View.model_rotation(Quat::from_rotation_y(heading));
            [FOOT_L, FOOT_R].map(|foot| step_ground((rotation * foot).x) - MODEL_Y)
        };
        let live = feet_under(AIM);
        let presented = feet_under(STRAFE);
        assert!(
            (live[0] - presented[0]).abs() > 0.1,
            "fixture: the live and presented headings put the left foot on \
             different sides of the step ({live:?} vs {presented:?})"
        );
        let ticked = inputs(&registry);
        assert!((ticked.heading_yaw - AIM).abs() < 1.0e-5, "live heading");
        assert_eq!(ticked.foot_count, 2);
        for (slot, foot) in ticked.feet.iter().take(2).enumerate() {
            assert!(foot.hit, "live foot {slot} finds ground");
            assert!(
                (foot.contact_height - live[slot]).abs() < 1.0e-3,
                "live foot {slot}: {} under the live heading, expected {}",
                foot.contact_height,
                live[slot]
            );
        }

        // Delayed presentation (target 2.5) draws the strafing samples; the
        // re-probe reads the heading present wrote.
        present_client_pawns(&buffer, &owners, &allocator, &mut registry, 5, 0.5);
        let drawn = *registry.get_component::<Transform>(pawn).unwrap();
        assert!(
            (drawn.position - pose.position).length() < POS_EPS,
            "drawn where the live pose stands"
        );
        assert!(
            (inputs(&registry).heading_yaw - STRAFE).abs() < 1.0e-5,
            "present wrote the delayed sample's heading"
        );
        probe_presented_client_pawn_feet(
            &owners,
            &mut registry,
            &world,
            &[],
            &movers,
            &store,
            0.25,
        );
        let reprobed = inputs(&registry);
        assert_eq!(reprobed.foot_count, 2);
        assert!((reprobed.heading_yaw - STRAFE).abs() < 1.0e-5);
        for (slot, foot) in reprobed.feet.iter().take(2).enumerate() {
            assert!(foot.hit, "foot {slot} finds ground");
            assert!(
                (foot.contact_height - presented[slot]).abs() < 1.0e-3,
                "foot {slot}: {} should sit under the presented heading plus turn \
                 ({}), not the live heading ({})",
                foot.contact_height,
                presented[slot],
                live[slot]
            );
        }
    }
}
