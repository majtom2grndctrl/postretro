// Client-side reconciliation of the local predicted pawn against an authoritative
// snapshot record: merge the authoritative movement subset,
// restore the authoritative transform, prune command history through the host ack,
// replay the unacked tail, snap the reconciled gameplay state into the registry, and
// classify the resulting correction to seed (or skip) the decaying presentation
// offset that smooths the local first-person camera.
// See: context/lib/networking.md · context/lib/movement.md
//
// Boundary: this is the registry-touching orchestration; the durable prediction
// state (history ring, presentation offset, classification thresholds) lives in
// `prediction.rs`. `client.rs` only surfaces the authoritative record
// (`LocalReconcileInput`); this glue reconciles it. The movement-only
// `replay_with_armed` helper (also in `prediction.rs`) is the sole movement path —
// no AI/weapons/death, guaranteed by its registry-free signature.

use postretro_net::wire::WirePlayerMovementState;

use crate::collision::MovingBody;
use crate::collision::moving::{CombinedCollisionWorld, MoverPose, MoverPoseSource};
use crate::movement::MovementCollisionSource;
use crate::netcode::client::MoverHistoryBuffer;
use crate::netcode::movement_state::merge_wire_into_movement_state_checked;
use crate::netcode::prediction::{
    ArmedPawn, ClientPrediction, CorrectionClass, classify_correction,
};
use crate::netcode::prediction::{LocalTeleportAdoption, replay_with_armed};
use postretro_collision::EnvironmentView;
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::PlayerMovementComponent;

/// Reconcile the local predicted pawn against the authoritative record carried in a
/// snapshot. Returns the [`CorrectionClass`] of the applied correction, or `None`
/// when nothing was reconciled (prediction not armed to this pawn, the pawn is
/// missing/has no movement component, or the record was for a different pawn). The
/// returned class is the harness seam — it asserts the engine took the expected
/// smoothed/snapped path.
///
/// Steps (the AC contract):
/// 1. **Merge** the `PlayerMovementState` subset onto the EXISTING descriptor-derived
///    component via [`merge_wire_into_movement_state_checked`] — never reconstructs one.
/// 2. **Restore** the authoritative `Transform`.
/// 3. **Prune** command history through `acked_tick` ([`ClientPrediction::prune_through_ack`]).
///    Special case: `acked_tick == None` after prediction has started is an
///    authoritative RESET — clear history and apply the baseline WITHOUT pruning by
///    tick.
/// 4. **Replay** the remaining (unacked) commands with the movement-only
///    [`replay_with_armed`], each rotated into the pawn's replayed teleport frame.
/// 5. **Write back** the reconciled `(Transform, PlayerMovementComponent)` to the
///    registry — the gameplay-authoritative snap, read by collision/AI/future prediction.
/// 6. **Classify + smooth** the correction (`predicted_pose - reconciled_pose`):
///    compose a smoothed correction onto the in-flight presentation offset; for a
///    teleport, clear the offset, report a [`LocalTeleportAdoption`], and clear
///    history only for a plain teleport-floor correction (an identity change keeps
///    it). Outside a protected finite life-state glide, a composed offset at or
///    past the teleport floor also clears the offset, reports an eye-only cut,
///    keeps history and returns [`CorrectionClass::Teleport`]. Life-state glides
///    remain smoothed above that floor; non-finite offsets and genuine teleport
///    mismatches still cut. The newly armed pawn's first merged record adopts
///    silently and clears the offset.
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(crate) fn reconcile_local_pawn(
    registry: &mut EntityRegistry,
    prediction: &mut ClientPrediction,
    entity_id: EntityId,
    authoritative_transform: Transform,
    movement: Option<&WirePlayerMovementState>,
    acked_tick: Option<u32>,
    collision: &impl MovementCollisionSource,
    environment: EnvironmentView<'_>,
    dt: f32,
) -> Option<CorrectionClass> {
    reconcile_local_pawn_with_mover_history(
        registry,
        prediction,
        entity_id,
        authoritative_transform,
        movement,
        acked_tick,
        0,
        None,
        collision,
        environment,
        dt,
        &Default::default(),
    )
}

/// Reconcile with a server-tick-addressed mover history source for replay. The
/// wrapper above preserves existing static/live collision callers; production client
/// snapshot apply uses this path so carry/release during replay reads mover poses from
/// the authoritative tick axis instead of the live post-apply mover table.
/// The history is taken mutably because replay resolves each replayed tick's
/// mover poses into the history's memo before that tick's queries run.
#[allow(clippy::too_many_arguments)]
pub(crate) fn reconcile_local_pawn_with_mover_history(
    registry: &mut EntityRegistry,
    prediction: &mut ClientPrediction,
    entity_id: EntityId,
    authoritative_transform: Transform,
    movement: Option<&WirePlayerMovementState>,
    acked_tick: Option<u32>,
    authoritative_server_tick: u32,
    mut mover_history: Option<&mut MoverHistoryBuffer>,
    collision: &impl MovementCollisionSource,
    environment: EnvironmentView<'_>,
    dt: f32,
    life_state_tables: &crate::life_state_tables::LifeStateTables,
) -> Option<CorrectionClass> {
    // Only reconcile the armed local pawn, and only the entity it maps to. A record
    // for a stale/other entity is ignored (the caller filters by NetworkId, but the
    // armed-entity match is the load-bearing guard).
    let armed: ArmedPawn = prediction.armed()?;
    if armed.entity_id != entity_id {
        return None;
    }

    // The local pawn must already carry a descriptor-derived component to merge onto
    // (entity_model.md §7b: the wire subset never constructs one). If it is absent the
    // client has not materialized the pawn's movement component yet; skip this record.
    let mut component: PlayerMovementComponent = registry
        .get_component::<PlayerMovementComponent>(entity_id)
        .ok()?
        .clone();
    let previous_life_state = registry
        .get_component::<PlayerMovementComponent>(entity_id)
        .ok()?;
    // Compare the received identity before the table-history gate: a new table
    // may still be in flight, but its movement correction must already glide.
    let life_state_changed = movement.is_some_and(|wire| {
        (wire.life_state, wire.life_state_table_revision)
            != (component.life_state, component.life_state_table_revision)
    });
    let predicted_teleport = (
        component.teleport.generation,
        component.teleport.accumulated_yaw,
        component.teleport.last_teleporter,
    );

    // The pre-reconcile predicted pose: what the client currently shows for the pawn
    // (the latest forward-predicted state in the registry). The correction is measured
    // against this so the presentation offset glides from the predicted pose to the
    // reconciled one.
    let predicted_transform = registry.get_component::<Transform>(entity_id).ok().copied();

    // 1. Merge the authoritative movement subset onto the existing component.
    if let Some(wire) = movement {
        let base_collision = collision.combined_collision(MovingBody::Player);
        let teleporter_count = base_collision.static_world.teleporters.records().len();
        if !crate::netcode::movement_state::teleport_indices_fit(&wire.teleport, teleporter_count) {
            log::warn!("[Net] skipping local reconcile with unknown teleporter reference");
            return None;
        }
        if !merge_wire_into_movement_state_checked(&mut component, wire, |mover_id| {
            mover_history
                .as_deref()
                .and_then(|history| history.pose(mover_id))
                .is_some()
                || base_collision.poses.pose(mover_id).is_some()
        }) {
            log::warn!(
                "[Net] skipping local reconcile with unknown ground or vault mover reference"
            );
            return None;
        }
    }

    // 2. Restore from the authoritative transform.
    let mut reconciled_transform = authoritative_transform;

    // 3. Prune / reset. `None` ack after prediction started is an authoritative reset:
    //    the host has resolved none of the client's commands, so the baseline replaces
    //    the entire predicted ring — clear history, do NOT prune by tick, do NOT replay.
    let prediction_started = !prediction.history().is_empty();
    let is_reset = acked_tick.is_none() && prediction_started;
    if is_reset {
        prediction.clear_history();
    } else if let Some(tick) = acked_tick {
        prediction.prune_through_ack(tick);
    }

    if movement.is_some() {
        life_state_tables.gate_merged(
            &mut component,
            previous_life_state,
            prediction.history().len(),
        );
    }

    // 4. Replay the remaining (unacked) commands on top of the authoritative baseline.
    //    Only an ack leaves anything to replay: with no ack the history is either
    //    empty or was just cleared as a reset. Threads collision/environment/dt
    //    through the movement-only replay so the reconciled tail matches the forward
    //    prediction; each replayed tick resolves the environment at its own replayed
    //    position inside `movement::tick`.
    if let Some(ack) = acked_tick {
        let base_collision = collision.combined_collision(MovingBody::Player);
        for entry in prediction.history().iter() {
            let sim = crate::netcode::wire_convert::input_command_to_sim_at_yaw(
                &entry.command,
                component.teleport.accumulated_yaw,
            );
            // Each retained command maps by its own tick through the ack, as the
            // predicted-tick clock this snapshot rebased to maps it, so a ring
            // that lost entries (cap, teleport-floor clear, unrecorded commands
            // before the first merge) still replays each input against the mover
            // tick live prediction gave it.
            let server_tick =
                authoritative_server_tick.wrapping_add(entry.client_tick.wrapping_sub(ack));
            // Resolve every mover once for this tick; the replayed movement's
            // queries then read the memo instead of re-extrapolating per cast.
            if let Some(history) = mover_history.as_deref_mut() {
                history.resolve_replay_tick(server_tick, dt);
            }
            let replay_collision = ReplayCollisionSource {
                base: base_collision,
                mover_history: mover_history.as_deref(),
            };
            let (next_transform, next_movement, _events) = replay_with_armed(
                reconciled_transform,
                component,
                sim.movement,
                &replay_collision,
                environment,
                dt,
                entry.bodies.as_slice(),
                |index| {
                    base_collision
                        .static_world
                        .teleporters
                        .armed(registry, index)
                },
            );
            reconciled_transform = next_transform;
            component = next_movement;
        }
    }

    // 5. Snap the gameplay-authoritative state into the registry: transform + movement
    //    component. Collision, AI, and future prediction read this immediately — and
    //    "registry is truth, history is a command log" means the NEXT predict_tick
    //    chains from THIS reconciled pose (it reads `prev` from the registry, never a
    //    stored history pose), so the correction is not silently overwritten by a
    //    prediction chained off the stale pre-reconcile pose.
    //
    //    Stamp previous == current for the local pawn (`set_presentation_transform`) so
    //    its transform-history is coherent the instant the snap lands, NOT only after the
    //    next predicted tick re-stamps it. Reconcile runs once per frame BEFORE the tick
    //    loop; on a zero-tick frame no `client_predict_tick` follows to fix the history,
    //    and the render-stage `interpolated_transform` for the pawn mesh would otherwise
    //    lerp the stale pre-reconcile previous against the snapped current — a one-frame
    //    velocity-proportional smear. Smoothing of the FIRST-PERSON eye is carried
    //    separately by the decaying presentation offset (step 6); the gameplay pose +
    //    mesh snap cleanly. The teleport branch below re-stamps the same way (its
    //    `set_presentation_transform` call) after clearing history.
    let _ = registry.set_presentation_transform(entity_id, reconciled_transform);
    let _ = registry.set_component(entity_id, component.clone());
    // The first record for a newly armed pawn is adopted silently: no cue, cut or
    // view turn. Only a merged movement payload carries the pawn's teleport record,
    // so only it consumes the flag; a movement-less record before it is silent too
    // rather than classified against a record the client has never held. Each such
    // write moves the pawn from a pose the client never predicted (the gated pawn
    // may have walked or teleported on the host), so it asks the app to hold the
    // camera at the written eye instead of blending to it from the stale one.
    if prediction.first_record_pending() {
        if movement.is_some() {
            prediction.mark_first_record_adopted();
        }
        prediction.clear_presentation_offset();
        prediction.first_record_hold = Some(entity_id);
        return Some(CorrectionClass::Ordinary);
    }

    // 6. Classify the correction (predicted - reconciled) and smooth or snap. With no
    //    prior predicted pose (first arming snapshot) there is nothing to correct.
    let Some(predicted) = predicted_transform else {
        return Some(CorrectionClass::Ordinary);
    };
    let correction = predicted.position - reconciled_transform.position;
    let magnitude = correction.length();
    let included_dash = prediction.unacked_window_included_dash();
    let teleport_changed = predicted_teleport
        != (
            component.teleport.generation,
            component.teleport.accumulated_yaw,
            component.teleport.last_teleporter,
        );
    let class = if teleport_changed {
        CorrectionClass::Teleport
    } else if life_state_changed
        && magnitude.is_finite()
        && magnitude >= crate::netcode::prediction::TELEPORT_CORRECTION_MIN_M
    {
        CorrectionClass::OversizedSmoothed
    } else {
        classify_correction(magnitude, included_dash)
    };

    match class {
        CorrectionClass::Teleport => {
            // Snap hard: no smoothed glide. A plain teleport-floor correction clears
            // the predicted ring (the trajectory diverged too far to replay onto); a
            // teleport identity change keeps it, since every retained command's
            // stamp already rotated it into the replayed frame. Both clear the
            // presentation offset. The prev == current stamp that leaves no
            // render-blend slide across the cut already happened in step 5
            // (`set_presentation_transform`).
            if !teleport_changed {
                prediction.clear_history();
            }
            prediction.clear_presentation_offset();
            let generation_advance = component
                .teleport
                .generation
                .wrapping_sub(predicted_teleport.0);
            prediction.teleport_adoptions.push(LocalTeleportAdoption {
                entity_id,
                yaw_delta: component.teleport.accumulated_yaw - predicted_teleport.1,
                camera_cut: true,
                identity_changed: teleport_changed,
                arrival: reconciled_transform.position,
                cue_teleporter: (generation_advance > 0
                    && generation_advance < 128
                    && component.teleport.last_teleporter != postretro_foundation::NO_TELEPORTER)
                    .then_some(component.teleport.last_teleporter),
            });
        }
        CorrectionClass::Ordinary | CorrectionClass::Dash | CorrectionClass::OversizedSmoothed => {
            // Smooth: the registry snapped to the reconciled pose; compose the
            // correction onto the in-flight presentation offset so the rendered
            // first-person eye stays put this frame and glides to the authoritative
            // pose over a few ticks.
            if matches!(class, CorrectionClass::OversizedSmoothed) {
                log::debug!(
                    "[Net] oversized local correction {magnitude:.3} m smoothed (above the ordinary cap)"
                );
            }
            if prediction.seed_presentation_offset_with_life_change(correction, life_state_changed)
            {
                // The composed offset reached the teleport floor (or was non-finite):
                // the eye snaps, by the rule a single correction there follows. Only
                // the eye cuts. The reconcile was ordinary, so history stays, the
                // teleport record did not move (no view turn or cue) and carry is kept.
                log::debug!(
                    "[Net] composed local correction offset reached the teleport floor or went non-finite; eye snaps"
                );
                prediction.teleport_adoptions.push(LocalTeleportAdoption {
                    entity_id,
                    yaw_delta: 0.0,
                    camera_cut: true,
                    identity_changed: false,
                    arrival: reconciled_transform.position,
                    cue_teleporter: None,
                });
                return Some(CorrectionClass::Teleport);
            }
        }
    }

    Some(class)
}

/// Mover poses for one replayed tick: the history memo resolved for that tick,
/// falling back to the live table for movers with no history.
struct ReplayCollisionSource<'a> {
    base: CombinedCollisionWorld<'a>,
    mover_history: Option<&'a MoverHistoryBuffer>,
}

impl MoverPoseSource for ReplayCollisionSource<'_> {
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        self.mover_history
            .and_then(|history| history.replay_pose(mover_id))
            .or_else(|| self.base.poses.pose(mover_id))
    }
}

impl MovementCollisionSource for ReplayCollisionSource<'_> {
    fn combined_collision(&self, body: MovingBody) -> CombinedCollisionWorld<'_> {
        CombinedCollisionWorld::new(self.base.static_world, self.base.movers, self, body)
    }
}

#[cfg(test)]
mod tests {
    mod life_states;
    use super::*;

    use crate::collision::CollisionWorld;
    use glam::{Quat, Vec3};

    use postretro_net::wire::{
        InputCommand, NetworkId, WireFireButtonState, WireGroundRef, WireMovementInput,
        WireMovementState, WirePlayerMovementState,
    };

    use crate::kinematic_mover::{MoverTickState, MoverTickStateTable};
    use crate::netcode::client::MoverHistorySample;
    use crate::netcode::movement_state::movement_state_to_wire;
    use crate::netcode::prediction::{
        DASH_CORRECTION_MAX_M, ORDINARY_CORRECTION_MAX_M, TELEPORT_CORRECTION_MIN_M,
    };
    use postretro_entities::{KinematicMoverComponent, KinematicMoverMode};
    use postretro_foundation::{
        AirParams, BoolOrIr, CapsuleParams, DashParams, FallParams, ForgivenessParams,
        GroundParams, GroundRef, NumberOrIr, PlayerMovementDescriptor, SlopeParams, SpeedParams,
    };

    const EPSILON: f32 = 1e-4;
    const DT: f32 = 1.0 / 60.0;
    const GRAVITY: f32 = -20.0;
    const START: Vec3 = Vec3::new(0.0, 1.21, 0.0);

    fn floor_world() -> CollisionWorld {
        let points = vec![
            Vec3::new(-500.0, 0.0, -500.0),
            Vec3::new(500.0, 0.0, -500.0),
            Vec3::new(500.0, 0.0, 500.0),
            Vec3::new(-500.0, 0.0, 500.0),
        ];
        let triangles = vec![[0, 2, 1], [0, 3, 2]];
        CollisionWorld::from_triangles_for_test(points, triangles)
    }

    fn descriptor() -> PlayerMovementDescriptor {
        PlayerMovementDescriptor {
            sounds: None,
            shared: SlopeParams::footing_only(45.0).into(),
            capsule: CapsuleParams {
                radius: 0.4,
                half_height: 0.8,
                eye_height: 0.5,
            },
            ground: GroundParams {
                speed: SpeedParams {
                    walk: 7.0,
                    run: 11.0,
                    crouch: 3.0,
                },
                accel: 10.0,
                step_height: 0.3,
                friction: GroundParams::DEFAULT_FRICTION,
                stop_speed: GroundParams::DEFAULT_STOP_SPEED,
            },
            air: AirParams {
                forward_steer: 0.0,
                accel: 0.7,
                max_control_speed: 0.5,
                bunny_hop: false,
                jumps: 0,
                jump_velocity: 5.5,
                climb_jump_cap: 5.5,
                jump_ceiling: 0.0,
            },
            fall: FallParams {
                terminal_velocity: 40.0,
            },
            stuck_stop_enabled: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_ENABLED,
            stuck_stop_threshold: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_THRESHOLD,
            dash: Some(DashParams {
                boost_speed: NumberOrIr::Literal(18.0),
                momentum_retention: NumberOrIr::Literal(0.65),
                steer_control: NumberOrIr::Literal(0.2),
                dash_drag: NumberOrIr::Literal(18.0),
                cooldown_ms: NumberOrIr::Literal(250.0),
                air_dashes: 0,
                preserve_vertical: BoolOrIr::Literal(false),
            }),
            forgiveness: Some(ForgivenessParams {
                coyote_ms: 0.0,
                jump_buffer_ms: 0.0,
            }),
            crouch: None,
            slide: None,
            swim: None,
            vault: None,
            view_feel: None,
        }
    }

    fn component() -> PlayerMovementComponent {
        PlayerMovementComponent::from_descriptor(&descriptor())
    }

    /// Spawn an armed local pawn at `START` carrying both a Transform and a
    /// descriptor-derived movement component, and arm `prediction` to it. Returns the
    /// pawn's `EntityId`.
    fn spawn_armed_pawn(
        registry: &mut EntityRegistry,
        prediction: &mut ClientPrediction,
        network_id: NetworkId,
    ) -> EntityId {
        let id = registry.spawn(Transform {
            position: START,
            ..Transform::default()
        });
        registry.set_component(id, component()).unwrap();
        prediction.arm(network_id, id);
        prediction.mark_first_record_adopted();
        id
    }

    fn forward_command(client_tick: u32, dash_pressed: bool) -> InputCommand {
        InputCommand {
            quick_button: postretro_net::wire::WireFireButtonState {
                pressed: false,
                active: false,
            },
            teleport_yaw_stamp: 0.0,
            secondary_button: postretro_net::wire::WireFireButtonState {
                pressed: false,
                active: false,
            },
            activation: postretro_net::wire::WireActivationInput::default(),
            client_tick,
            movement: WireMovementInput {
                assist_held: false,
                wish_dir: [0.0, 1.0],
                jump_pressed: false,
                dash_pressed,
                running: true,
                crouch_intent: false,
                facing_yaw: 0.0,
                use_pressed: false,
                drop_pressed: false,
                trade_pressed: false,
                aim_pitch: 0.0,
                firing_slot: 0,
            },
            fire_button: WireFireButtonState {
                pressed: false,
                active: false,
            },
            reload: false,
        }
    }

    fn neutral_command(client_tick: u32) -> InputCommand {
        InputCommand {
            quick_button: postretro_net::wire::WireFireButtonState {
                pressed: false,
                active: false,
            },
            teleport_yaw_stamp: 0.0,
            secondary_button: postretro_net::wire::WireFireButtonState {
                pressed: false,
                active: false,
            },
            activation: postretro_net::wire::WireActivationInput::default(),
            client_tick,
            movement: WireMovementInput {
                assist_held: false,
                wish_dir: [0.0, 0.0],
                jump_pressed: false,
                dash_pressed: false,
                running: false,
                crouch_intent: false,
                facing_yaw: 0.0,
                use_pressed: false,
                drop_pressed: false,
                trade_pressed: false,
                aim_pitch: 0.0,
                firing_slot: 0,
            },
            fire_button: WireFireButtonState {
                pressed: false,
                active: false,
            },
            reload: false,
        }
    }

    /// The authoritative movement wire payload for a fresh grounded pawn (the host's
    /// resolved state). Velocity zeroed so the merge is observable.
    fn authoritative_movement() -> WirePlayerMovementState {
        let mut wire = movement_state_to_wire(&component(), 0.0);
        wire.velocity = [0.0, 0.0, 0.0];
        wire.ground = WireGroundRef::World;
        wire.movement_state = WireMovementState::Normal;
        wire
    }

    fn predicted_position(registry: &EntityRegistry, id: EntityId) -> Vec3 {
        registry.get_component::<Transform>(id).unwrap().position
    }

    // --- Reconcile merges movement state, restores the transform, prunes through the
    // ack, replays the remaining commands, and writes the reconciled state back. ---
    #[test]
    fn reconcile_merges_restores_prunes_replays_and_writes_back() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let net = NetworkId(7);
        let id = spawn_armed_pawn(&mut registry, &mut prediction, net);

        // Forward-predict 4 ticks (client_tick 0..=3), writing the predicted state to
        // the registry like `client_predict_tick` does.
        let mut prev = (
            *registry.get_component::<Transform>(id).unwrap(),
            registry
                .get_component::<PlayerMovementComponent>(id)
                .unwrap()
                .clone(),
        );
        for tick in 0..4u32 {
            let (t, m) = prediction
                .predict_tick(
                    forward_command(tick, false),
                    prev.clone(),
                    &world,
                    postretro_collision::EnvironmentView::level_only(GRAVITY),
                    DT,
                )
                .unwrap();
            registry.set_component(id, t).unwrap();
            registry.set_component(id, m.clone()).unwrap();
            prev = (t, m);
        }
        assert_eq!(prediction.history().len(), 4);

        // The authoritative record acks through tick 1 and restores a transform a hair
        // behind the predicted pose (a small ordinary correction).
        let predicted_before = predicted_position(&registry, id);
        let auth_transform = Transform {
            position: Vec3::new(0.0, 1.21, predicted_before.z + 0.05),
            ..Transform::default()
        };
        let mut auth_move = authoritative_movement();
        auth_move.velocity = [0.0, 0.0, -7.0];

        let class = reconcile_local_pawn(
            &mut registry,
            &mut prediction,
            id,
            auth_transform,
            Some(&auth_move),
            Some(1),
            &world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
        )
        .expect("armed pawn reconciles");

        // Pruned through ack 1: ticks 0,1 dropped, ticks 2,3 replayed and remain.
        let remaining: Vec<u32> = prediction.history().iter().map(|e| e.client_tick).collect();
        assert_eq!(remaining, vec![2, 3], "history pruned through the ack");

        // The merge wrote the authoritative velocity onto the EXISTING component
        // (then replay advanced it). Grounded forward replay keeps the pawn grounded.
        let reconciled = registry
            .get_component::<PlayerMovementComponent>(id)
            .unwrap();
        assert!(reconciled.is_grounded(), "reconciled pawn is grounded");

        // The reconciled transform replayed the 2 unacked commands from the
        // authoritative baseline: it advanced forward (-Z) from auth_transform.
        let reconciled_z = predicted_position(&registry, id).z;
        assert!(
            reconciled_z < auth_transform.position.z - EPSILON,
            "two unacked forward commands replayed onto the authoritative baseline (z={reconciled_z})"
        );

        // A small correction classifies as ordinary (or oversized-smoothed if the
        // replay diverged), never a teleport.
        assert_ne!(
            class,
            CorrectionClass::Teleport,
            "small correction is smoothed"
        );
    }

    /// Predict ten ticks into bodies that move and change number, reconcile from
    /// the host state the prediction started at, and return the predicted and the
    /// reconciled pawn. `forget_bodies` drops the recorded bodies first.
    fn predict_past_bodies_and_reconcile(
        forget_bodies: bool,
    ) -> [(Transform, PlayerMovementComponent); 2] {
        use crate::movement::body_spacing::{BodyKind, BodySize, NearBodies, SpacedBody};
        let world = floor_world();
        let environment = postretro_collision::EnvironmentView::level_only(GRAVITY);
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(7));
        // Tick 0 is acked, so the host state is the pawn as it left that tick.
        let mut prev = prediction
            .predict_tick(
                forward_command(0, false),
                (
                    *registry.get_component::<Transform>(id).unwrap(),
                    component(),
                ),
                &world,
                environment,
                DT,
            )
            .unwrap();
        let host = prev.clone();
        for tick in 1..=10u32 {
            let body = |kind, x: f32, z: f32| SpacedBody {
                centre: START + Vec3::new(x, 0.0, z + 0.03 * tick as f32),
                size: BodySize {
                    radius: 0.35,
                    reach: 0.35,
                    kind,
                },
                half_extent: 0.9,
            };
            // The second body appears half way, nearer than the first.
            let candidates = [
                (1, body(BodyKind::Npc, 0.2, -1.2)),
                (9, body(BodyKind::Player, -0.3, -0.9)),
            ];
            let own = postretro_sim::body_spacing::player_body(&prev.1, prev.0.position);
            let near = NearBodies::nearest(
                5,
                &own,
                candidates.into_iter().take(if tick > 5 { 2 } else { 1 }),
            );
            let (transform, movement, _) = prediction
                .predict_tick_with_events_and_armed(
                    forward_command(tick, false),
                    prev,
                    &world,
                    environment,
                    DT,
                    near,
                    |_| false,
                )
                .unwrap();
            prev = (transform, movement);
        }
        registry.set_component(id, prev.0).unwrap();
        registry.set_component(id, prev.1.clone()).unwrap();
        if forget_bodies {
            prediction.forget_bodies_for_test();
        }
        reconcile_local_pawn(
            &mut registry,
            &mut prediction,
            id,
            host.0,
            Some(&movement_state_to_wire(&host.1, 0.0)),
            Some(0),
            &world,
            environment,
            DT,
        )
        .expect("armed pawn reconciles");
        let reconciled = (
            *registry.get_component::<Transform>(id).unwrap(),
            registry
                .get_component::<PlayerMovementComponent>(id)
                .unwrap()
                .clone(),
        );
        [prev, reconciled]
    }

    // C3: replaying an unchanged history from an unchanged host state gives back
    // the prediction bit for bit, though the bodies moved and changed every tick.
    #[test]
    fn replay_reads_the_bodies_each_tick_was_predicted_with() {
        let [predicted, replayed] = predict_past_bodies_and_reconcile(false);
        assert_eq!(
            predicted.0.position.to_array().map(f32::to_bits),
            replayed.0.position.to_array().map(f32::to_bits)
        );
        assert_eq!(
            predicted.1.velocity.to_array().map(f32::to_bits),
            replayed.1.velocity.to_array().map(f32::to_bits)
        );
        assert_eq!(predicted, replayed);

        // The bodies are what the replay needs: without them it lands elsewhere.
        let [predicted, replayed] = predict_past_bodies_and_reconcile(true);
        assert!((predicted.0.position - replayed.0.position).length() > 0.1);
    }

    // --- Ordinary correction: seeds a nonzero, decaying presentation offset; the
    // registry transform snaps immediately while the presented pose lags + converges. ---
    #[test]
    fn ordinary_correction_seeds_decaying_offset_registry_snaps() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(1));

        // One predicted tick so there is a predicted pose to correct against.
        let prev = (
            *registry.get_component::<Transform>(id).unwrap(),
            component(),
        );
        let (t, m) = prediction
            .predict_tick(
                forward_command(0, false),
                prev,
                &world,
                postretro_collision::EnvironmentView::level_only(GRAVITY),
                DT,
            )
            .unwrap();
        registry.set_component(id, t).unwrap();
        registry.set_component(id, m).unwrap();
        let predicted = predicted_position(&registry, id);

        // Authoritative pose 0.2 m off the predicted pose (well under the ordinary cap),
        // acking all commands so nothing replays — the correction is purely the
        // baseline-vs-predicted delta.
        let off = 0.2_f32;
        assert!(off <= ORDINARY_CORRECTION_MAX_M);
        let auth_transform = Transform {
            position: predicted + Vec3::new(off, 0.0, 0.0),
            ..Transform::default()
        };
        let class = reconcile_local_pawn(
            &mut registry,
            &mut prediction,
            id,
            auth_transform,
            Some(&authoritative_movement()),
            Some(0),
            &world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
        )
        .unwrap();
        assert_eq!(class, CorrectionClass::Ordinary);

        // Registry snapped to the authoritative pose immediately.
        assert!(
            (predicted_position(&registry, id) - auth_transform.position).length() < EPSILON,
            "registry transform snaps to the reconciled pose"
        );
        // A nonzero presentation offset was seeded; the presented pose still shows the
        // pre-reconcile predicted pose.
        let offset = prediction.presentation_offset();
        assert!(offset.length() > EPSILON, "a nonzero offset is seeded");
        let presented = prediction.present_local_pose(auth_transform);
        assert!(
            (presented.position - predicted).length() < EPSILON,
            "the presented pose lags at the predicted pose the frame the correction lands"
        );

        // It decays toward zero across predicted fixed ticks and converges.
        let before = offset.length();
        prediction.decay_presentation_offset();
        let after = prediction.presentation_offset().length();
        assert!(after < before, "the offset decays each fixed tick");
        for _ in 0..64 {
            prediction.decay_presentation_offset();
        }
        assert_eq!(
            prediction.presentation_offset(),
            Vec3::ZERO,
            "the offset converges to exactly zero"
        );
    }

    // --- Dash correction (above the ordinary cap, within the dash cap) on a window
    // whose unacked tail crossed a dash classifies as Dash. The dash entry stays
    // unacked (client_tick 5, ack 4), so it replays and the window crosses a dash;
    // a lateral baseline offset puts the resulting correction in the dash band. ---
    #[test]
    fn dash_correction_on_dash_tick_classifies_as_dash() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(2));

        // One dash tick at client_tick 5; ack 4 leaves it unacked so it replays.
        let prev = (
            *registry.get_component::<Transform>(id).unwrap(),
            component(),
        );
        let (t, m) = prediction
            .predict_tick(
                forward_command(5, true),
                prev,
                &world,
                postretro_collision::EnvironmentView::level_only(GRAVITY),
                DT,
            )
            .unwrap();
        registry.set_component(id, t).unwrap();
        registry.set_component(id, m).unwrap();
        let predicted = predicted_position(&registry, id);

        // Baseline laterally offset so the post-replay correction lands above the
        // ordinary cap and within the dash cap. The lateral component dominates the
        // small per-tick replay delta, keeping the magnitude in the dash band.
        let off = 1.0_f32;
        let auth_transform = Transform {
            position: predicted + Vec3::new(off, 0.0, 0.0),
            ..Transform::default()
        };

        let class = reconcile_local_pawn(
            &mut registry,
            &mut prediction,
            id,
            auth_transform,
            Some(&authoritative_movement()),
            Some(4),
            &world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
        )
        .unwrap();
        assert!(
            prediction.unacked_window_included_dash(),
            "the unacked tail still crosses a dash"
        );
        // The measured correction must sit in the dash band for the classification to
        // be meaningful (derived from the named caps, not a magic number). It is the
        // registry's move, not the presentation offset, which composes with any
        // remainder in flight.
        let correction = (predicted - predicted_position(&registry, id)).length();
        assert!(
            correction > ORDINARY_CORRECTION_MAX_M && correction <= DASH_CORRECTION_MAX_M,
            "correction {correction} m lands in the dash band ({ORDINARY_CORRECTION_MAX_M}..={DASH_CORRECTION_MAX_M})"
        );
        assert_eq!(
            class,
            CorrectionClass::Dash,
            "dash-window correction classifies as Dash"
        );
    }

    // --- Teleport (>= TELEPORT floor): clears history + offset, snaps the registry,
    // and stamps previous/current transform equal (no render-blend slide). ---
    #[test]
    fn teleport_correction_clears_history_offset_and_stamps_prev_equal_current() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(3));

        // Predict two ticks and seed a stale offset to prove the teleport clears it.
        let prev = (
            *registry.get_component::<Transform>(id).unwrap(),
            component(),
        );
        let (t, m) = prediction
            .predict_tick(
                forward_command(0, false),
                prev.clone(),
                &world,
                postretro_collision::EnvironmentView::level_only(GRAVITY),
                DT,
            )
            .unwrap();
        registry.set_component(id, t).unwrap();
        registry.set_component(id, m.clone()).unwrap();
        prediction
            .predict_tick(
                forward_command(1, false),
                (t, m),
                &world,
                postretro_collision::EnvironmentView::level_only(GRAVITY),
                DT,
            )
            .unwrap();
        assert!(!prediction.seed_presentation_offset(Vec3::new(0.1, 0.0, 0.0)));
        let predicted = predicted_position(&registry, id);

        // Authoritative pose a teleport-distance away, acking all so nothing replays.
        let far = TELEPORT_CORRECTION_MIN_M + 1.0;
        let auth_transform = Transform {
            position: predicted + Vec3::new(far, 0.0, 0.0),
            ..Transform::default()
        };
        let class = reconcile_local_pawn(
            &mut registry,
            &mut prediction,
            id,
            auth_transform,
            Some(&authoritative_movement()),
            Some(1),
            &world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
        )
        .unwrap();
        assert_eq!(class, CorrectionClass::Teleport);

        // History + offset cleared; registry snapped to the authoritative pose.
        assert!(prediction.history().is_empty(), "teleport clears history");
        assert_eq!(
            prediction.presentation_offset(),
            Vec3::ZERO,
            "teleport clears the presentation offset"
        );
        assert!(
            (predicted_position(&registry, id) - auth_transform.position).length() < EPSILON,
            "registry snaps to the authoritative pose"
        );
        // prev == current: the render blend reproduces the snapped pose at any alpha.
        let at_zero = registry.interpolated_transform(id, 0.0).unwrap();
        let at_one = registry.interpolated_transform(id, 1.0).unwrap();
        assert!(
            (at_zero.position - at_one.position).length() < EPSILON,
            "previous and current transform are stamped equal (no teleport slide)"
        );
    }

    // --- Presentation-offset composition (P18). Helpers drive the production order:
    // reconcile at frame start, then each fixed tick predicts and decays once. ---

    /// Predict one neutral tick from the registry pose and write it back, as
    /// `client_predict_tick` does.
    fn predict_neutral(
        registry: &mut EntityRegistry,
        prediction: &mut ClientPrediction,
        id: EntityId,
        client_tick: u32,
        world: &CollisionWorld,
    ) {
        let prev = (
            *registry.get_component::<Transform>(id).unwrap(),
            registry
                .get_component::<PlayerMovementComponent>(id)
                .unwrap()
                .clone(),
        );
        let (t, m) = prediction
            .predict_tick(
                neutral_command(client_tick),
                prev,
                world,
                postretro_collision::EnvironmentView::level_only(GRAVITY),
                DT,
            )
            .unwrap();
        registry.set_component(id, t).unwrap();
        registry.set_component(id, m).unwrap();
    }

    /// Reconcile against an authoritative pose at `position`, acking `ack`.
    fn reconcile_at(
        registry: &mut EntityRegistry,
        prediction: &mut ClientPrediction,
        id: EntityId,
        position: Vec3,
        wire: &WirePlayerMovementState,
        ack: u32,
        world: &CollisionWorld,
    ) -> CorrectionClass {
        reconcile_local_pawn(
            registry,
            prediction,
            id,
            Transform {
                position,
                ..Transform::default()
            },
            Some(wire),
            Some(ack),
            world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
        )
        .expect("armed pawn reconciles")
    }

    /// The presented local pose: registry transform plus the presentation offset.
    fn presented_position(
        registry: &EntityRegistry,
        prediction: &ClientPrediction,
        id: EntityId,
    ) -> Vec3 {
        prediction
            .present_local_pose(*registry.get_component::<Transform>(id).unwrap())
            .position
    }

    // Regression: a correction landing before the previous one decayed made the
    // camera jump.
    #[test]
    fn correction_before_previous_decayed_composes_and_presented_eye_stays_continuous() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(20));
        let wire = authoritative_movement();
        predict_neutral(&mut registry, &mut prediction, id, 0, &world);
        predict_neutral(&mut registry, &mut prediction, id, 1, &world);

        // A: a small correction, tick 1 left unacked.
        let a_at = predicted_position(&registry, id) + Vec3::new(0.3, 0.0, 0.0);
        let class_a = reconcile_at(&mut registry, &mut prediction, id, a_at, &wire, 0, &world);
        assert_eq!(class_a, CorrectionClass::Ordinary);

        // One fixed tick: predict, then decay once. A is still settling.
        predict_neutral(&mut registry, &mut prediction, id, 2, &world);
        prediction.decay_presentation_offset();
        let remainder = prediction.presentation_offset();
        assert!(
            remainder.length() > 0.1,
            "A's offset is still in flight: {remainder:?}"
        );
        let eye_before = presented_position(&registry, &prediction, id);
        let registry_before = predicted_position(&registry, id);

        // B lands before A decays: a correction along another axis.
        let b_at = registry_before + Vec3::new(0.0, 0.0, 0.25);
        let class_b = reconcile_at(&mut registry, &mut prediction, id, b_at, &wire, 1, &world);
        assert_eq!(class_b, CorrectionClass::Ordinary);

        let eye_after = presented_position(&registry, &prediction, id);
        assert!(
            (eye_after - eye_before).length() < EPSILON,
            "the presented eye is continuous across B: before {eye_before:?}, after {eye_after:?}"
        );
        let b_correction = registry_before - predicted_position(&registry, id);
        assert!(b_correction.length() > 0.1, "B moved the registry");
        assert!(
            (prediction.presentation_offset() - (remainder + b_correction)).length() < EPSILON,
            "the offset is A's remainder plus B"
        );
        assert!(prediction.teleport_adoptions.is_empty(), "no cut");
    }

    // --- Two corrections in one frame (no tick between them): the presented eye
    // never moves, and the offset is the sum of both. ---
    #[test]
    fn two_corrections_in_one_frame_leave_presented_eye_continuous() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(21));
        let wire = authoritative_movement();
        for tick in 0..3 {
            predict_neutral(&mut registry, &mut prediction, id, tick, &world);
        }
        let eye_before_a = presented_position(&registry, &prediction, id);
        let registry_before_a = predicted_position(&registry, id);

        let a_at = registry_before_a + Vec3::new(0.3, 0.0, 0.0);
        let class_a = reconcile_at(&mut registry, &mut prediction, id, a_at, &wire, 0, &world);
        assert_eq!(class_a, CorrectionClass::Ordinary);
        let offset_a = prediction.presentation_offset();
        let eye_before_b = presented_position(&registry, &prediction, id);
        let registry_before_b = predicted_position(&registry, id);

        let b_at = registry_before_b + Vec3::new(0.0, 0.0, -0.35);
        let class_b = reconcile_at(&mut registry, &mut prediction, id, b_at, &wire, 1, &world);
        assert_eq!(class_b, CorrectionClass::Ordinary);
        let eye_after_b = presented_position(&registry, &prediction, id);

        assert!(
            (eye_after_b - eye_before_b).length() < EPSILON,
            "continuous across B: before {eye_before_b:?}, after {eye_after_b:?}"
        );
        assert!(
            (eye_after_b - eye_before_a).length() < EPSILON,
            "the eye has not moved across both corrections"
        );
        let b_correction = registry_before_b - predicted_position(&registry, id);
        assert!(
            (prediction.presentation_offset() - (offset_a + b_correction)).length() < EPSILON,
            "the offset composes A and B"
        );
        assert!(prediction.teleport_adoptions.is_empty(), "no cut");
    }

    // --- Refuse: a teleport-class correction clears an in-flight offset, whether it
    // is a plain teleport-floor correction or a teleport-record mismatch at a short
    // distance, and the next correction starts from zero. ---
    #[test]
    fn teleport_class_correction_clears_in_flight_offset_and_next_correction_does_not_compose() {
        for identity_change in [false, true] {
            let world = floor_world();
            let mut registry = EntityRegistry::new();
            let mut prediction = ClientPrediction::new();
            let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(22));
            let mut wire = authoritative_movement();
            predict_neutral(&mut registry, &mut prediction, id, 0, &world);
            let a_at = predicted_position(&registry, id) + Vec3::new(0.3, 0.0, 0.0);
            reconcile_at(&mut registry, &mut prediction, id, a_at, &wire, 0, &world);
            assert!(prediction.presentation_offset().length() > 0.1);

            predict_neutral(&mut registry, &mut prediction, id, 1, &world);
            prediction.decay_presentation_offset();
            assert!(
                prediction.presentation_offset().length() > 0.1,
                "an offset is in flight at the teleport-class correction"
            );
            let shift = if identity_change {
                wire.teleport.generation = wire.teleport.generation.wrapping_add(1);
                Vec3::new(0.2, 0.0, 0.0)
            } else {
                Vec3::new(TELEPORT_CORRECTION_MIN_M + 1.0, 0.0, 0.0)
            };
            let t_at = predicted_position(&registry, id) + shift;
            let class = reconcile_at(&mut registry, &mut prediction, id, t_at, &wire, 1, &world);
            assert_eq!(
                class,
                CorrectionClass::Teleport,
                "identity change {identity_change}"
            );
            assert_eq!(prediction.presentation_offset(), Vec3::ZERO);

            predict_neutral(&mut registry, &mut prediction, id, 2, &world);
            let before = predicted_position(&registry, id);
            let c_at = before + Vec3::new(0.0, 0.0, 0.2);
            let class_c = reconcile_at(&mut registry, &mut prediction, id, c_at, &wire, 2, &world);
            assert_eq!(class_c, CorrectionClass::Ordinary);
            let c_correction = before - predicted_position(&registry, id);
            assert!(
                (prediction.presentation_offset() - c_correction).length() < EPSILON,
                "identity change {identity_change}: the next correction starts from zero, offset {:?}",
                prediction.presentation_offset()
            );
        }
    }

    // --- Refuse: a first-record adoption clears an in-flight offset, and the next
    // correction starts from zero. ---
    #[test]
    fn first_record_adoption_clears_in_flight_offset_and_next_correction_does_not_compose() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(23));
        let wire = authoritative_movement();
        predict_neutral(&mut registry, &mut prediction, id, 0, &world);
        let a_at = predicted_position(&registry, id) + Vec3::new(0.3, 0.0, 0.0);
        reconcile_at(&mut registry, &mut prediction, id, a_at, &wire, 0, &world);
        assert!(prediction.presentation_offset().length() > 0.1);

        // A new pawn identity on the same entity: its first record adopts silently.
        prediction.arm(NetworkId(24), id);
        assert!(prediction.first_record_pending());
        let adopt_at = predicted_position(&registry, id) + Vec3::new(0.0, 0.0, 0.4);
        reconcile_at(
            &mut registry,
            &mut prediction,
            id,
            adopt_at,
            &wire,
            0,
            &world,
        );
        assert!(
            !prediction.first_record_pending(),
            "the first record adopted"
        );
        assert_eq!(prediction.first_record_hold, Some(id));
        assert_eq!(prediction.presentation_offset(), Vec3::ZERO);

        predict_neutral(&mut registry, &mut prediction, id, 1, &world);
        let before = predicted_position(&registry, id);
        let c_at = before + Vec3::new(-0.25, 0.0, 0.0);
        let class_c = reconcile_at(&mut registry, &mut prediction, id, c_at, &wire, 1, &world);
        assert_eq!(class_c, CorrectionClass::Ordinary);
        let c_correction = before - predicted_position(&registry, id);
        assert!(
            (prediction.presentation_offset() - c_correction).length() < EPSILON,
            "the next correction starts from zero, offset {:?}",
            prediction.presentation_offset()
        );
    }

    // --- Two sub-floor corrections whose composed offset reaches the teleport floor
    // snap the eye: offset cleared, an eye-cut-only adoption reported, and history
    // kept, since each reconcile was ordinary. ---
    #[test]
    fn composed_offset_at_teleport_floor_snaps_with_camera_cut_and_keeps_history() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(25));
        let wire = authoritative_movement();
        for tick in 0..3 {
            predict_neutral(&mut registry, &mut prediction, id, tick, &world);
        }

        let before_a = predicted_position(&registry, id);
        let a_at = before_a + Vec3::new(2.0, 0.0, 0.0);
        let class_a = reconcile_at(&mut registry, &mut prediction, id, a_at, &wire, 0, &world);
        assert_ne!(class_a, CorrectionClass::Teleport, "A alone smooths");
        let a_magnitude = (before_a - predicted_position(&registry, id)).length();

        let before_b = predicted_position(&registry, id);
        let b_at = before_b + Vec3::new(1.5, 0.0, 0.0);
        let class_b = reconcile_at(&mut registry, &mut prediction, id, b_at, &wire, 1, &world);
        let b_magnitude = (before_b - predicted_position(&registry, id)).length();
        assert!(
            a_magnitude < TELEPORT_CORRECTION_MIN_M && b_magnitude < TELEPORT_CORRECTION_MIN_M,
            "each correction is under the floor: {a_magnitude} m, {b_magnitude} m"
        );
        assert!(a_magnitude + b_magnitude >= TELEPORT_CORRECTION_MIN_M);

        assert_eq!(
            class_b,
            CorrectionClass::Teleport,
            "the composed offset snaps"
        );
        assert_eq!(prediction.presentation_offset(), Vec3::ZERO);
        let remaining: Vec<u32> = prediction.history().iter().map(|e| e.client_tick).collect();
        assert_eq!(remaining, vec![2], "history is kept past the ack");
        assert_eq!(
            prediction.teleport_adoptions,
            vec![LocalTeleportAdoption {
                entity_id: id,
                yaw_delta: 0.0,
                camera_cut: true,
                identity_changed: false,
                arrival: predicted_position(&registry, id),
                cue_teleporter: None,
            }],
            "an eye cut only: no view turn, carry detach or cue"
        );
    }

    // --- A `local_player` record with a `None` ack AFTER prediction started is an
    // authoritative reset: clears history, applies the baseline, does NOT prune/replay. ---
    #[test]
    fn none_ack_after_prediction_started_resets_to_baseline() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(4));

        // Prediction has started: a few predicted ticks in the ring.
        let mut prev = (
            *registry.get_component::<Transform>(id).unwrap(),
            component(),
        );
        for tick in 0..3u32 {
            let (t, m) = prediction
                .predict_tick(
                    forward_command(tick, false),
                    prev.clone(),
                    &world,
                    postretro_collision::EnvironmentView::level_only(GRAVITY),
                    DT,
                )
                .unwrap();
            registry.set_component(id, t).unwrap();
            registry.set_component(id, m.clone()).unwrap();
            prev = (t, m);
        }
        assert!(!prediction.history().is_empty());

        // A None-ack baseline well away from the predicted pose.
        let baseline = Transform {
            position: Vec3::new(5.0, 1.21, -2.0),
            ..Transform::default()
        };
        reconcile_local_pawn(
            &mut registry,
            &mut prediction,
            id,
            baseline,
            Some(&authoritative_movement()),
            None,
            &world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
        )
        .unwrap();

        // History cleared (reset), and the registry holds the baseline verbatim — NOT
        // a replayed-forward pose (no commands were replayed).
        assert!(
            prediction.history().is_empty(),
            "None ack after start clears history"
        );
        assert!(
            (predicted_position(&registry, id) - baseline.position).length() < EPSILON,
            "the baseline is applied verbatim with no replay"
        );
    }

    // --- A `None` ack BEFORE prediction has started (empty ring) applies the baseline
    // without treating it as a reset (nothing to prune/replay anyway). ---
    #[test]
    fn none_ack_before_prediction_started_applies_baseline() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(5));
        assert!(prediction.history().is_empty());

        // The realistic arming snapshot: the baseline matches the spawn pose closely
        // (here a small step from START), so it is an ordinary correction — NOT a reset
        // (the None-ack reset path only triggers once prediction has started).
        let baseline = Transform {
            position: START + Vec3::new(0.1, 0.0, 0.0),
            ..Transform::default()
        };
        let class = reconcile_local_pawn(
            &mut registry,
            &mut prediction,
            id,
            baseline,
            Some(&authoritative_movement()),
            None,
            &world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
        )
        .unwrap();
        assert_eq!(
            class,
            CorrectionClass::Ordinary,
            "arming-snapshot baseline applies cleanly"
        );
        assert!(
            (predicted_position(&registry, id) - baseline.position).length() < EPSILON,
            "baseline applied"
        );
    }

    // Regression: replay used the live mover pose source for every unacked command,
    // so mover carry during reconciliation could miss the authoritative tick delta.
    #[test]
    fn replay_uses_mover_history_pose_for_carry_tick() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(6));

        let mut start_component = component();
        start_component.ground = GroundRef::Mover(42);
        registry.set_component(id, start_component.clone()).unwrap();
        prediction
            .predict_tick(
                neutral_command(5),
                (
                    *registry.get_component::<Transform>(id).unwrap(),
                    start_component,
                ),
                &world,
                postretro_collision::EnvironmentView::level_only(GRAVITY),
                DT,
            )
            .unwrap();
        assert_eq!(prediction.history().len(), 1);

        let mut authoritative = authoritative_movement();
        authoritative.ground = WireGroundRef::Mover(42);
        authoritative.velocity = [0.0, 0.0, 0.0];

        let mover_phase = KinematicMoverComponent::new(
            42,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO, Vec3::X],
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
        let mut history = MoverHistoryBuffer::default();
        history.record(
            42,
            MoverHistorySample {
                server_tick: 11,
                pose: MoverPose {
                    transform: Transform::default(),
                    linear_velocity: Vec3::new(12.0, 0.0, 0.0),
                    tick_delta: Vec3::new(0.2, 0.0, 0.0),
                    angular_velocity: Vec3::ZERO,
                    tick_rotation_delta: Quat::IDENTITY,
                    carry_yaw: false,
                    tick_dt: DT,
                },
                phase: mover_phase,
            },
        );

        reconcile_local_pawn_with_mover_history(
            &mut registry,
            &mut prediction,
            id,
            Transform {
                position: START,
                ..Transform::default()
            },
            Some(&authoritative),
            Some(4),
            10,
            Some(&mut history),
            &world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
            &Default::default(),
        )
        .unwrap();

        let replayed = predicted_position(&registry, id);
        assert!(
            (replayed.x - (START.x + 0.2)).abs() < EPSILON,
            "replayed command consumed mover carry delta for server tick 11"
        );
    }

    // Regression: angular replay fell back to the live mover table, so a
    // reconciled rider could stay stationary and detach without spin velocity.
    #[test]
    fn replay_uses_historical_angular_pose_instead_of_wrong_live_pose() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(16));

        let mut start_component = component();
        start_component.ground = GroundRef::Mover(42);
        registry.set_component(id, start_component.clone()).unwrap();
        prediction
            .predict_tick(
                neutral_command(5),
                (
                    *registry.get_component::<Transform>(id).unwrap(),
                    start_component,
                ),
                &world,
                postretro_collision::EnvironmentView::level_only(GRAVITY),
                DT,
            )
            .unwrap();

        let mut authoritative = authoritative_movement();
        authoritative.ground = WireGroundRef::Mover(42);
        authoritative.velocity = [0.0, 0.0, 0.0];

        let mover_phase = KinematicMoverComponent::new(
            42,
            postretro_entities::KinematicMoverConfig {
                waypoints: vec![Vec3::ZERO],
                waypoint_names: vec!["pivot".to_string()],
                speed_mps: 0.0,
                wait_ms: 0.0,
                mode: KinematicMoverMode::PingPong,
                started: true,
                spin_axis: Vec3::Y,
                initial_spin_rate_rad_s: 2.0,
                spin_accel_rad_s2: 0.0,
                carry_yaw: false,
            },
        );
        let historical_rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let mut history = MoverHistoryBuffer::default();
        history.record(
            42,
            MoverHistorySample {
                server_tick: 11,
                pose: MoverPose {
                    transform: Transform::default(),
                    linear_velocity: Vec3::ZERO,
                    tick_delta: Vec3::ZERO,
                    angular_velocity: Vec3::Y * 2.0,
                    tick_rotation_delta: historical_rotation,
                    carry_yaw: false,
                    tick_dt: DT,
                },
                phase: mover_phase,
            },
        );

        let mut wrong_live_pose = MoverTickStateTable::default();
        wrong_live_pose.publish(
            42,
            MoverTickState {
                entity: id,
                transform: Transform::default(),
                linear_velocity: Vec3::ZERO,
                tick_delta: Vec3::ZERO,
                angular_velocity: Vec3::ZERO,
                tick_rotation_delta: Quat::IDENTITY,
                carry_yaw: false,
                tick_dt: DT,
            },
        );
        let live_collision =
            CombinedCollisionWorld::new(&world, &[], &wrong_live_pose, MovingBody::Player);
        let authoritative_transform = Transform {
            position: Vec3::new(1.0, START.y, 0.0),
            ..Transform::default()
        };

        reconcile_local_pawn_with_mover_history(
            &mut registry,
            &mut prediction,
            id,
            authoritative_transform,
            Some(&authoritative),
            Some(4),
            10,
            Some(&mut history),
            &live_collision,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
            &Default::default(),
        )
        .unwrap();

        let replayed = predicted_position(&registry, id);
        let expected_position = historical_rotation * authoritative_transform.position;
        assert!(
            (Vec3::new(replayed.x, 0.0, replayed.z)
                - Vec3::new(expected_position.x, 0.0, expected_position.z))
            .length()
                < EPSILON,
            "historical angular delta must revolve the planted rider; replayed={replayed:?}"
        );
        let velocity = registry
            .get_component::<PlayerMovementComponent>(id)
            .unwrap()
            .velocity;
        let expected_tangent = (Vec3::Y * 2.0).cross(expected_position);
        assert!(
            (Vec3::new(velocity.x, 0.0, velocity.z)
                - Vec3::new(expected_tangent.x, 0.0, expected_tangent.z))
            .length()
                < EPSILON,
            "historical angular velocity must drive tangential detach; velocity={velocity:?}"
        );
    }

    #[test]
    fn reconcile_rejects_unknown_ground_mover_reference() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(7));

        let before = registry
            .get_component::<PlayerMovementComponent>(id)
            .unwrap()
            .clone();
        let mut authoritative = authoritative_movement();
        authoritative.ground = WireGroundRef::Mover(99);

        let class = reconcile_local_pawn(
            &mut registry,
            &mut prediction,
            id,
            Transform {
                position: START + Vec3::X,
                ..Transform::default()
            },
            Some(&authoritative),
            Some(0),
            &world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
        );

        assert_eq!(class, None);
        let after = registry
            .get_component::<PlayerMovementComponent>(id)
            .unwrap();
        assert_eq!(after.ground, before.ground);
    }

    // Regression: a reconcile that landed while the command tail was still unacked
    // was silently overwritten by the NEXT predicted tick, because predict_tick
    // chained from the stored pre-reconcile history pose instead of the reconciled
    // registry state. Gameplay/collision/future-prediction diverged from authority
    // while only the presentation offset reflected the correction. With "registry is
    // truth, history is a command log", the next predict_tick chains from the
    // reconciled registry pose. This FAILS against the old chain-from-history.rs.
    #[test]
    fn next_predict_chains_from_reconciled_pose_with_unacked_tail() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(8));

        // Predict 4 ticks (client_tick 0..=3), chaining through the registry exactly
        // as client_predict_tick does.
        let mut prev = (
            *registry.get_component::<Transform>(id).unwrap(),
            registry
                .get_component::<PlayerMovementComponent>(id)
                .unwrap()
                .clone(),
        );
        for tick in 0..4u32 {
            let (t, m) = prediction
                .predict_tick(
                    forward_command(tick, false),
                    prev.clone(),
                    &world,
                    postretro_collision::EnvironmentView::level_only(GRAVITY),
                    DT,
                )
                .unwrap();
            registry.set_component(id, t).unwrap();
            registry.set_component(id, m.clone()).unwrap();
            prev = (t, m);
        }
        let pre_reconcile_pose = predicted_position(&registry, id);

        // Reconcile mid-stream: ack ONLY through tick 1, so ticks 2 and 3 stay UNACKED
        // (the realistic in-flight case). Apply a non-trivial baseline shift (+1.0 m
        // along +X) at the acked baseline so the reconciled pose is clearly distinct
        // from the pre-reconcile prediction.
        let auth_transform = Transform {
            position: Vec3::new(1.0, 1.21, pre_reconcile_pose.z),
            ..Transform::default()
        };
        reconcile_local_pawn(
            &mut registry,
            &mut prediction,
            id,
            auth_transform,
            Some(&authoritative_movement()),
            Some(1),
            &world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
        )
        .expect("armed pawn reconciles");

        // The registry now holds the reconciled pose (baseline + the 2 replayed unacked
        // forward commands): clearly shifted +X from the pre-reconcile prediction.
        let reconciled_pose = predicted_position(&registry, id);
        assert!(
            (reconciled_pose.x - pre_reconcile_pose.x) > 0.5,
            "the reconciled pose carries the +1.0 m baseline shift (x={})",
            reconciled_pose.x
        );

        // Predict the NEXT tick (client_tick 4) the way the real caller does: read
        // `prev` FRESH from the reconciled registry, predict, write back.
        let prev_next = (
            *registry.get_component::<Transform>(id).unwrap(),
            registry
                .get_component::<PlayerMovementComponent>(id)
                .unwrap()
                .clone(),
        );
        let (t, m) = prediction
            .predict_tick(
                forward_command(4, false),
                prev_next,
                &world,
                postretro_collision::EnvironmentView::level_only(GRAVITY),
                DT,
            )
            .unwrap();
        registry.set_component(id, t).unwrap();
        registry.set_component(id, m).unwrap();
        let next_pose = predicted_position(&registry, id);

        // The next predicted pose must be chained from the RECONCILED pose: it keeps
        // the +X baseline shift and advances forward (-Z) one more tick from there.
        // The old chain-from-history would discard the shift, landing back near the
        // pre-reconcile trajectory (x ~ 0).
        assert!(
            (next_pose.x - reconciled_pose.x).abs() < EPSILON,
            "the next prediction keeps the reconciled +X shift (next.x={}, reconciled.x={})",
            next_pose.x,
            reconciled_pose.x
        );
        assert!(
            next_pose.z < reconciled_pose.z - EPSILON,
            "the next prediction advances forward from the reconciled pose, not the stale one"
        );
        assert!(
            (next_pose.x - pre_reconcile_pose.x) > 0.5,
            "the correction was NOT overwritten by chaining off the pre-reconcile pose"
        );
    }

    // --- Reconcile is a no-op for an unarmed prediction or a mismatched entity. ---
    #[test]
    fn reconcile_no_ops_when_unarmed_or_entity_mismatch() {
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = registry.spawn(Transform {
            position: START,
            ..Transform::default()
        });
        registry.set_component(id, component()).unwrap();

        // Unarmed: None.
        assert!(
            reconcile_local_pawn(
                &mut registry,
                &mut prediction,
                id,
                Transform::default(),
                Some(&authoritative_movement()),
                Some(0),
                &world,
                postretro_collision::EnvironmentView::level_only(GRAVITY),
                DT,
            )
            .is_none(),
            "unarmed prediction does not reconcile"
        );

        // Armed to a DIFFERENT entity: a record for `id` is ignored.
        let other = registry.spawn(Transform::default());
        prediction.arm(NetworkId(9), other);
        assert!(
            reconcile_local_pawn(
                &mut registry,
                &mut prediction,
                id,
                Transform::default(),
                Some(&authoritative_movement()),
                Some(0),
                &world,
                postretro_collision::EnvironmentView::level_only(GRAVITY),
                DT,
            )
            .is_none(),
            "a record for a non-armed entity is ignored"
        );
    }
    #[test]
    fn o26_reconcile_missing_table_preserves_life_stamps_and_counts_replay_once() {
        use crate::life_state_tables::LifeStateTables;
        use postretro_combat_model::{EnvironmentTuning, FluidMovementTable, TuningPayload};
        use postretro_foundation::{LifeStateMovementProfile, LifeStateProfile, enter_life_state};
        let world = floor_world();
        let mut registry = EntityRegistry::new();
        let mut prediction = ClientPrediction::new();
        let id = spawn_armed_pawn(&mut registry, &mut prediction, NetworkId(7));
        let profile = LifeStateProfile {
            fire: false,
            movement: LifeStateMovementProfile {
                speed_scale: 0.3,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut previous = registry
            .get_component::<PlayerMovementComponent>(id)
            .unwrap()
            .clone();
        enter_life_state(&mut previous, 1, &profile, 7);
        previous.life_state_elapsed_ticks = 40;
        registry.set_component(id, previous).unwrap();
        let mut current = (
            *registry.get_component::<Transform>(id).unwrap(),
            registry
                .get_component::<PlayerMovementComponent>(id)
                .unwrap()
                .clone(),
        );
        for tick in 0..6 {
            current = prediction
                .predict_tick(
                    forward_command(tick, false),
                    current,
                    &world,
                    postretro_collision::EnvironmentView::level_only(GRAVITY),
                    DT,
                )
                .expect("armed prediction");
        }
        registry.set_component(id, current.0).unwrap();
        registry.set_component(id, current.1).unwrap();
        let before_elapsed = registry
            .get_component::<PlayerMovementComponent>(id)
            .unwrap()
            .life_state_elapsed_ticks;
        let mut payload = TuningPayload::new(
            None,
            TuningPayload::empty_wieldables(),
            EnvironmentTuning {
                level_gravity: GRAVITY,
                fluids: FluidMovementTable::default(),
                status_names: Vec::new(),
            },
        );
        payload.life_state_names = vec![(0, "alive".into()), (1, "down".into())];
        payload.life_state_profiles = vec![(1, profile)];
        payload.life_state_table_revision = 7;
        let mut tables = LifeStateTables::default();
        tables.install(&payload, Some(7));
        let mut wire = authoritative_movement();
        wire.life_state = 0;
        wire.life_state_table_revision = 8;
        wire.life_state_elapsed_ticks = 2;
        let authoritative_transform = *registry.get_component::<Transform>(id).unwrap();
        reconcile_local_pawn_with_mover_history(
            &mut registry,
            &mut prediction,
            id,
            authoritative_transform,
            Some(&wire),
            Some(2),
            10,
            None,
            &world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
            &tables,
        )
        .unwrap();
        let kept = registry
            .get_component::<PlayerMovementComponent>(id)
            .unwrap();
        assert_eq!((kept.life_state, kept.life_state_table_revision), (1, 7));
        assert_eq!(kept.life_state_elapsed_ticks, before_elapsed);
        assert!(!kept.life_fire);
        assert_eq!(kept.life_speed_scale, 0.3);
        payload.life_state_table_revision = 8;
        payload.life_state_profiles = vec![(0, LifeStateProfile::default())];
        tables.install(&payload, Some(7));
        wire.life_state_elapsed_ticks = 6;
        reconcile_local_pawn_with_mover_history(
            &mut registry,
            &mut prediction,
            id,
            authoritative_transform,
            Some(&wire),
            Some(5),
            11,
            None,
            &world,
            postretro_collision::EnvironmentView::level_only(GRAVITY),
            DT,
            &tables,
        )
        .unwrap();
        let adopted = registry
            .get_component::<PlayerMovementComponent>(id)
            .unwrap();
        assert_eq!(
            (
                adopted.life_state,
                adopted.life_state_table_revision,
                adopted.life_state_elapsed_ticks
            ),
            (0, 8, 6)
        );
        assert!(adopted.life_fire);
    }
}
