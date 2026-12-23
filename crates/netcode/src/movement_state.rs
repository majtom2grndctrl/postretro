// Engine<->wire movement-state conversion + merge (M15 Phase 3). Extracts the
// mutable tick subset of a `PlayerMovementComponent` into a
// `WirePlayerMovementState`, and merges a wire payload back onto an EXISTING
// descriptor-derived component WITHOUT disturbing descriptor-owned tuning.
// Shared by host snapshot production (Task 4) and `ClientReplication` (Task 5).
// See: context/lib/networking.md

use glam::Vec3;

use postretro_net::wire::{WireGroundRef, WireMovementState, WirePlayerMovementState};

use postretro_foundation::{GroundRef, MovementState, PlayerMovementComponent};

/// A wire teleport record is valid and every index it names — last teleporter
/// and each latch — names one of this client's `count` installed teleporters.
pub(crate) fn teleport_indices_fit(
    wire: &postretro_net::wire::WireTeleportState,
    count: usize,
) -> bool {
    wire.is_valid()
        && (wire.last_teleporter == postretro_net::wire::NO_WIRE_TELEPORTER
            || usize::from(wire.last_teleporter) < count)
        && wire.latches().all(|index| usize::from(index) < count)
}

/// Extract the mutable tick subset of a `PlayerMovementComponent` into its wire
/// mirror. Snapshots carry only fields that change tick-to-tick. Descriptor
/// tuning arrives separately in `TuningPayload` on Control, except `view_feel`,
/// which stays local; standing dimensions, stuck-stop config, and
/// `dash_programs` are never read here.
// Called by host snapshot production (`replication::capture::collect_payloads`); also
// consumed by reconciliation.
pub(crate) fn movement_state_to_wire(
    component: &PlayerMovementComponent,
    aim_pitch: f32,
) -> WirePlayerMovementState {
    let mut movement_state = movement_state_enum_to_wire(component.movement_state);
    if let WireMovementState::Sliding { floor_normal, .. } = &mut movement_state {
        *floor_normal = component
            .last_floor_normal
            .map(|normal| [normal.x, normal.y, normal.z]);
    }
    WirePlayerMovementState {
        life_state: component.life_state,
        life_state_elapsed_ticks: component.life_state_elapsed_ticks,
        life_state_table_revision: component.life_state_table_revision,
        assistable: component.assistable,
        teleport: postretro_net::wire::WireTeleportState::new(
            component.teleport.generation,
            component.teleport.accumulated_yaw,
            component.teleport.last_teleporter,
            &component.teleport.arrival_latches,
        )
        .expect(
            "pawn teleport state must be wire-valid: yaw wrapped to (-pi, pi], at most \
             u16::MAX latches, strictly ascending, none the no-teleporter index",
        ),
        velocity: [
            component.velocity.x,
            component.velocity.y,
            component.velocity.z,
        ],
        knockback_velocity: component.knockback_velocity.to_array(),
        push_velocity: component.push_velocity.to_array(),
        ground: ground_ref_to_wire(component.ground),
        air_jumps_remaining: component.air_jumps_remaining,
        air_dashes_remaining: component.air_dashes_remaining,
        dash_cooldown_ms: component.dash_cooldown_ms,
        air_ticks: component.air_ticks,
        movement_state,
        coyote_timer_ms: component.coyote_timer_ms,
        jump_buffer_timer_ms: component.jump_buffer_timer_ms,
        jump_spent: component.jump_spent,
        swim_reentry_latched: component.swim_reentry_latched,
        capsule_half_height: component.capsule.half_height,
        capsule_eye_height: component.capsule.eye_height,
        aim_pitch,
    }
}

/// Merge the mutable tick subset of a `WirePlayerMovementState` onto an EXISTING
/// descriptor-derived `PlayerMovementComponent`. This is the inverse of
/// [`movement_state_to_wire`], but it is a *merge*, not a constructor: it writes
/// only the mutable tick fields and the live capsule dimensions onto `component`,
/// leaving everything the descriptor owns untouched — every descriptor tuning
/// block, `view_feel`, `standing_*`, `stuck_stop_*`,
/// `cos_walkable`, the forgiveness *windows* (`coyote_ms`/`jump_buffer_ms`), and
/// the derived `dash_programs`. A reconcile/apply path materializes the component
/// from the local descriptor first, then merges authoritative tick state in here.
pub(crate) fn merge_wire_into_movement_state_checked(
    component: &mut PlayerMovementComponent,
    wire: &WirePlayerMovementState,
    ground_mover_known: impl Fn(u32) -> bool,
) -> bool {
    let Some(ground) = wire_ground_ref_to_foundation_checked(wire.ground, &ground_mover_known)
    else {
        return false;
    };
    // A vault onto a mover this client cannot resolve could never find its
    // target; refuse it like an unknown ground mover.
    if let WireMovementState::Vault {
        mover: Some(mover_id),
        ..
    } = wire.movement_state
        && !ground_mover_known(mover_id)
    {
        return false;
    }
    if !wire.teleport.is_valid() {
        return false;
    }
    component.teleport.generation = wire.teleport.generation;
    component.teleport.accumulated_yaw = wire.teleport.accumulated_yaw;
    component.teleport.last_teleporter = wire.teleport.last_teleporter;
    component.teleport.arrival_latches.clear();
    component
        .teleport
        .arrival_latches
        .extend(wire.teleport.latches());
    component.velocity = Vec3::new(wire.velocity[0], wire.velocity[1], wire.velocity[2]);
    component.knockback_velocity = Vec3::from_array(wire.knockback_velocity);
    component.push_velocity = Vec3::from_array(wire.push_velocity);
    component.ground = ground;
    component.air_jumps_remaining = wire.air_jumps_remaining;
    component.air_dashes_remaining = wire.air_dashes_remaining;
    component.dash_cooldown_ms = wire.dash_cooldown_ms;
    component.air_ticks = wire.air_ticks;
    if let WireMovementState::Sliding { floor_normal, .. } = wire.movement_state {
        component.last_floor_normal =
            floor_normal.map(|normal| Vec3::new(normal[0], normal[1], normal[2]));
    }
    component.movement_state = wire_to_movement_state_enum(wire.movement_state);
    component.coyote_timer_ms = wire.coyote_timer_ms;
    component.jump_buffer_timer_ms = wire.jump_buffer_timer_ms;
    component.jump_spent = wire.jump_spent;
    component.swim_reentry_latched = wire.swim_reentry_latched;
    component.life_state = wire.life_state;
    component.life_state_elapsed_ticks = wire.life_state_elapsed_ticks;
    component.life_state_table_revision = wire.life_state_table_revision;
    // `wire.assistable` is not merged: the local stamp stays derived from the
    // installed profile, like every other life-state stamp.
    // The live capsule dimensions are mutable tick state (the crouch intent
    // shrinks them); the standing reference dimensions are descriptor-owned and
    // deliberately not touched.
    component.capsule.half_height = wire.capsule_half_height;
    component.capsule.eye_height = wire.capsule_eye_height;
    true
}

/// Carry a pawn's live tick state onto a movement component just rebuilt from
/// new descriptor tuning (a client's tuning rebuild). The carried subset is
/// exactly what the wire mirrors — what a reconcile would restore from the host
/// — plus the forwarded floor normal, so the rebuild changes tuning and nothing
/// the host's pawn still holds: swim state, the re-entry latch and the 3D drift
/// layer included. A swimmer whose new tuning has no `swim` block then leaves
/// swim as an exit does
/// (`PlayerMovementComponent::leave_swim_without_swim_block`). The local vault
/// bar carries too: it is not on the wire, and a rebuild while dead would
/// otherwise let the next reconcile replay re-enter a vault.
pub(crate) fn carry_live_tick_state(
    rebuilt: &mut PlayerMovementComponent,
    live: &PlayerMovementComponent,
) {
    let wire = movement_state_to_wire(live, 0.0);
    // The live ground reference names a mover this client already resolved.
    merge_wire_into_movement_state_checked(rebuilt, &wire, |_| true);
    rebuilt.last_floor_normal = live.last_floor_normal;
    rebuilt.vault_barred = live.vault_barred;
    postretro_foundation::carry_life_state_stamps(live, rebuilt);
    rebuilt.leave_swim_without_swim_block();
    rebuilt.leave_vault_without_vault_block();
}

/// Map the engine `MovementState` to its wire mirror. Exhaustive (no `_` arm) so
/// a new state variant is a compile error here until its wire mapping is written
/// — the drift-guard discipline (testing_guide §"Drift guards derive from the
/// source") applied to the conversion itself.
fn movement_state_enum_to_wire(state: MovementState) -> WireMovementState {
    match state {
        MovementState::Normal => WireMovementState::Normal,
        MovementState::Dash { elapsed_ms, boost } => WireMovementState::Dash {
            elapsed_ms,
            boost: [boost.x, boost.y, boost.z],
        },
        MovementState::Crouching { eye_current } => WireMovementState::Crouching { eye_current },
        MovementState::Sliding {
            elapsed_ms,
            boost,
            eye_current,
        } => WireMovementState::Sliding {
            elapsed_ms,
            boost: [boost.x, boost.y, boost.z],
            eye_current,
            // The component-aware outer conversion supplies this field. Keep this
            // enum-only mirror total for the engine variant drift guard.
            floor_normal: None,
        },
        MovementState::Swim { fluid } => WireMovementState::Swim { fluid },
        MovementState::Vault {
            elapsed_ms,
            target,
            start_offset,
            mover,
            entry_speed,
        } => WireMovementState::Vault {
            elapsed_ms,
            target: target.to_array(),
            start_offset: start_offset.to_array(),
            mover,
            entry_speed,
        },
    }
}

/// The posture and footing a replicated movement state presents on a remote
/// avatar, which carries no local movement component to read them from. Built
/// from the same fields the host's own selection reads, so both peers agree.
pub(crate) fn wire_locomotion_stance(
    movement: &WirePlayerMovementState,
) -> crate::sim::LocomotionStance {
    let kind = wire_to_movement_state_enum(movement.movement_state).kind();
    crate::sim::LocomotionStance {
        posture: crate::sim::LocomotionPosture::from_movement_state(kind),
        footing: crate::sim::LocomotionFooting::from_movement(
            kind,
            movement.ground != WireGroundRef::Airborne,
            movement.air_ticks,
            movement.velocity[1],
            movement.jump_spent,
        ),
    }
}

/// Inverse of [`movement_state_enum_to_wire`]. Exhaustive (no `_` arm) for the
/// same drift-guard reason.
fn wire_to_movement_state_enum(state: WireMovementState) -> MovementState {
    match state {
        WireMovementState::Normal => MovementState::Normal,
        WireMovementState::Dash { elapsed_ms, boost } => MovementState::Dash {
            elapsed_ms,
            boost: Vec3::new(boost[0], boost[1], boost[2]),
        },
        WireMovementState::Crouching { eye_current } => MovementState::Crouching { eye_current },
        WireMovementState::Sliding {
            elapsed_ms,
            boost,
            eye_current,
            floor_normal: _,
        } => MovementState::Sliding {
            elapsed_ms,
            boost: Vec3::new(boost[0], boost[1], boost[2]),
            eye_current,
        },
        WireMovementState::Swim { fluid } => MovementState::Swim { fluid },
        WireMovementState::Vault {
            elapsed_ms,
            target,
            start_offset,
            mover,
            entry_speed,
        } => MovementState::Vault {
            elapsed_ms,
            target: Vec3::from_array(target),
            start_offset: Vec3::from_array(start_offset),
            mover,
            entry_speed,
        },
    }
}

fn ground_ref_to_wire(ground: GroundRef) -> WireGroundRef {
    match ground {
        GroundRef::Airborne => WireGroundRef::Airborne,
        GroundRef::World => WireGroundRef::World,
        GroundRef::Mover(mover_id) => WireGroundRef::Mover(mover_id),
    }
}

/// A remote pawn's ground, for presentation only. Apply has already rejected a
/// record naming a mover this client has not loaded (`unknown_ground_mover_id`).
pub(crate) fn wire_ground_ref_to_foundation(ground: WireGroundRef) -> GroundRef {
    match ground {
        WireGroundRef::Airborne => GroundRef::Airborne,
        WireGroundRef::World => GroundRef::World,
        WireGroundRef::Mover(mover_id) => GroundRef::Mover(mover_id),
    }
}

fn wire_ground_ref_to_foundation_checked(
    ground: WireGroundRef,
    ground_mover_known: &impl Fn(u32) -> bool,
) -> Option<GroundRef> {
    match ground {
        WireGroundRef::Airborne => Some(GroundRef::Airborne),
        WireGroundRef::World => Some(GroundRef::World),
        WireGroundRef::Mover(mover_id) if ground_mover_known(mover_id) => {
            Some(GroundRef::Mover(mover_id))
        }
        WireGroundRef::Mover(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_foundation::{
        AirParams, BoolOrIr, CapsuleParams, CrouchParams, DashParams, FallParams,
        ForgivenessParams, GroundParams, NumberOrIr, PlayerMovementDescriptor, SlideParams,
        SpeedParams, ViewFeelParams,
    };

    const EPSILON: f32 = 1e-6;

    /// A descriptor with dash, crouch, view-feel, and non-default tuning all set,
    /// so the merge test can prove the merge leaves every descriptor-owned field
    /// untouched (a bare minimal descriptor would have many fields at defaults,
    /// hiding an accidental overwrite).
    fn rich_descriptor() -> PlayerMovementDescriptor {
        PlayerMovementDescriptor {
            sounds: None,
            knockback: Default::default(),
            capsule: CapsuleParams {
                radius: 0.4,
                half_height: 0.8,
                eye_height: 0.5,
                spacing_radius: None,
            },
            ground: GroundParams {
                speed: SpeedParams {
                    walk: 7.0,
                    run: 11.0,
                    crouch: 3.0,
                },
                accel: 10.0,
                step_height: 0.3,
                max_slope: 45.0,
                friction: GroundParams::DEFAULT_FRICTION,
                stop_speed: GroundParams::DEFAULT_STOP_SPEED,
            },
            air: AirParams {
                forward_steer: 0.1,
                accel: 0.7,
                max_control_speed: 0.5,
                bunny_hop: true,
                jumps: 2,
                jump_velocity: 5.5,
                climb_jump_cap: 5.5,
                jump_ceiling: 0.0,
            },
            fall: FallParams {
                terminal_velocity: 40.0,
            },
            stuck_stop_enabled: true,
            stuck_stop_threshold: 0.01,
            dash: Some(DashParams {
                boost_speed: NumberOrIr::Literal(18.0),
                momentum_retention: NumberOrIr::Literal(0.5),
                steer_control: NumberOrIr::Literal(0.3),
                dash_drag: NumberOrIr::Literal(2.0),
                cooldown_ms: NumberOrIr::Literal(900.0),
                air_dashes: 1,
                preserve_vertical: BoolOrIr::Literal(false),
            }),
            forgiveness: Some(ForgivenessParams {
                coyote_ms: 120.0,
                jump_buffer_ms: 100.0,
            }),
            crouch: Some(CrouchParams {
                half_height: 0.4,
                eye_height: 0.25,
                transition_rate: 8.0,
            }),
            slide: Some(SlideParams {
                min_speed: 8.0,
                slide_drag: 2.0,
                slope_assist: 1.0,
                steer_rate: 180.0,
                entry_boost: 1.0,
                min_duration_ms: 100.0,
            }),
            swim: None,
            vault: None,
            view_feel: Some(ViewFeelParams {
                bob: None,
                tilt: None,
                sway: None,
                impulse: None,
                pose: None,
            }),
        }
    }

    fn sample_wire_state() -> WirePlayerMovementState {
        WirePlayerMovementState {
            life_state: 255,
            life_state_elapsed_ticks: 0,
            life_state_table_revision: 0,
            assistable: false,
            teleport: Default::default(),
            knockback_velocity: [0.0; 3],
            push_velocity: [0.0; 3],
            velocity: [1.0, -2.0, 3.5],
            ground: WireGroundRef::World,
            air_jumps_remaining: 1,
            air_dashes_remaining: 0,
            dash_cooldown_ms: 250.0,
            air_ticks: 4,
            movement_state: WireMovementState::Dash {
                elapsed_ms: 33.0,
                boost: [4.0, 0.0, -1.0],
            },
            coyote_timer_ms: 12.0,
            jump_buffer_timer_ms: 8.0,
            jump_spent: true,
            swim_reentry_latched: true,
            capsule_half_height: 0.4,
            capsule_eye_height: 0.25,
            aim_pitch: 0.75,
        }
    }

    fn swimming_descriptor() -> PlayerMovementDescriptor {
        let mut desc = rich_descriptor();
        desc.swim = Some(postretro_foundation::SwimParams {
            speed: 4.5,
            accel: 6.0,
            sink_speed: 0.8,
            enter_depth: 0.5,
            exit_depth: 0.35,
            fluid_jump_velocity: Some(6.5),
        });
        desc
    }

    fn live_swimmer() -> PlayerMovementComponent {
        let mut live = PlayerMovementComponent::from_descriptor(&swimming_descriptor());
        live.movement_state = MovementState::Swim { fluid: 2 };
        live.velocity = Vec3::new(1.0, 0.6, 0.0);
        live.push_velocity = Vec3::new(0.5, 2.0, 0.0);
        live.swim_reentry_latched = true;
        live.air_ticks = 4;
        live
    }

    // A client tuning rebuild (a weapon pickup, a host reload)
    // keeps a swimmer swimming with its velocity, 3D drift and latch, and takes
    // the new tuning.
    #[test]
    fn tuning_rebuild_carries_a_swimmers_live_tick_state() {
        let mut retuned = swimming_descriptor();
        retuned.ground.speed.run += 2.0;
        let mut rebuilt = PlayerMovementComponent::from_descriptor(&retuned);
        let live = live_swimmer();
        carry_live_tick_state(&mut rebuilt, &live);
        assert_eq!(rebuilt.movement_state, MovementState::Swim { fluid: 2 });
        assert_eq!(rebuilt.velocity, live.velocity);
        assert_eq!(rebuilt.push_velocity, live.push_velocity);
        assert!(rebuilt.swim_reentry_latched);
        assert_eq!(rebuilt.air_ticks, 4);
        assert_eq!(rebuilt.ground_params.speed.run, retuned.ground.speed.run);
    }

    // New tuning without a swim block leaves swim as an exit does: `Normal`, the
    // vertical drift folded into total velocity, the latch cleared.
    #[test]
    fn tuning_rebuild_without_a_swim_block_leaves_swim_and_folds_vertical_drift() {
        let mut rebuilt = PlayerMovementComponent::from_descriptor(&rich_descriptor());
        let live = live_swimmer();
        carry_live_tick_state(&mut rebuilt, &live);
        assert_eq!(rebuilt.movement_state, MovementState::Normal);
        assert_eq!(rebuilt.push_velocity, Vec3::new(0.5, 0.0, 0.0));
        assert_eq!(rebuilt.velocity, live.velocity, "total velocity unchanged");
        assert!(!rebuilt.swim_reentry_latched);
    }

    // While swimming the drift layer is 3D; its vertical part crosses the
    // wire and merges back, so a reconcile replay restores the current.
    #[test]
    fn swimming_component_round_trips_its_vertical_drift() {
        let mut component = PlayerMovementComponent::from_descriptor(&rich_descriptor());
        component.movement_state = MovementState::Swim { fluid: 1 };
        component.push_velocity = Vec3::new(0.5, 2.0, -0.25);
        component.velocity = Vec3::new(0.5, 0.4, -0.25);

        let wire = movement_state_to_wire(&component, 0.0);
        assert_eq!(wire.push_velocity, [0.5, 2.0, -0.25]);
        let mut rebuilt = PlayerMovementComponent::from_descriptor(&rich_descriptor());
        assert!(merge_wire_into_movement_state_checked(
            &mut rebuilt,
            &wire,
            |_| true
        ));
        assert_eq!(rebuilt.push_velocity, component.push_velocity);
        assert_eq!(rebuilt.movement_state, component.movement_state);
    }

    #[test]
    fn component_to_wire_round_trips_mutable_subset() {
        let mut component = PlayerMovementComponent::from_descriptor(&rich_descriptor());
        // Drive the mutable subset to non-default values, then extract and merge
        // back into a fresh component and confirm the subset survives.
        component.life_state = 7;
        component.life_state_elapsed_ticks = 98765;
        component.life_state_table_revision = 241;
        component.assistable = true;
        component.velocity = Vec3::new(2.0, -0.5, 9.0);
        component.knockback_velocity = Vec3::new(1.0, 0.0, 6.0);
        component.push_velocity = Vec3::new(-2.5, 0.0, 0.75);
        component.set_grounded(false);
        component.air_jumps_remaining = 1;
        component.air_dashes_remaining = 1;
        component.dash_cooldown_ms = 400.0;
        component.air_ticks = 6;
        component.movement_state = MovementState::Sliding {
            elapsed_ms: 42.0,
            boost: Vec3::new(8.0, 0.0, -3.0),
            eye_current: 0.33,
        };
        component.last_floor_normal = Some(Vec3::new(-0.25, 0.968_245_86, 0.0));
        component.coyote_timer_ms = 50.0;
        component.jump_buffer_timer_ms = 20.0;
        component.jump_spent = true;
        component.swim_reentry_latched = true;
        component.capsule.half_height = 0.4;
        component.capsule.eye_height = 0.25;

        let wire = movement_state_to_wire(&component, 0.75);
        assert!(
            wire.assistable,
            "the stamp rides the wire for remote readers"
        );
        let mut rebuilt = PlayerMovementComponent::from_descriptor(&rich_descriptor());
        assert!(merge_wire_into_movement_state_checked(
            &mut rebuilt,
            &wire,
            |_| true
        ));

        // The local stamp is derived from the installed profile, never the wire.
        assert!(!rebuilt.assistable);
        assert_eq!(rebuilt.life_state, component.life_state);
        assert_eq!(
            rebuilt.life_state_elapsed_ticks,
            component.life_state_elapsed_ticks
        );
        assert_eq!(
            rebuilt.life_state_table_revision,
            component.life_state_table_revision
        );
        assert!((rebuilt.velocity - component.velocity).length() < EPSILON);
        assert!((rebuilt.knockback_velocity - component.knockback_velocity).length() < EPSILON);
        assert!((rebuilt.push_velocity - component.push_velocity).length() < EPSILON);
        assert_eq!(rebuilt.is_grounded(), component.is_grounded());
        assert_eq!(rebuilt.air_jumps_remaining, component.air_jumps_remaining);
        assert_eq!(rebuilt.air_dashes_remaining, component.air_dashes_remaining);
        assert!((rebuilt.dash_cooldown_ms - component.dash_cooldown_ms).abs() < EPSILON);
        assert_eq!(rebuilt.air_ticks, component.air_ticks);
        assert_eq!(rebuilt.movement_state, component.movement_state);
        assert_eq!(rebuilt.last_floor_normal, component.last_floor_normal);
        assert!((rebuilt.coyote_timer_ms - component.coyote_timer_ms).abs() < EPSILON);
        assert!((rebuilt.jump_buffer_timer_ms - component.jump_buffer_timer_ms).abs() < EPSILON);
        assert_eq!(rebuilt.jump_spent, component.jump_spent);
        assert_eq!(rebuilt.swim_reentry_latched, component.swim_reentry_latched);
        assert!((rebuilt.capsule.half_height - component.capsule.half_height).abs() < EPSILON);
        assert!((rebuilt.capsule.eye_height - component.capsule.eye_height).abs() < EPSILON);
    }

    #[test]
    fn merge_writes_mutable_subset_and_leaves_descriptor_fields_untouched() {
        let mut component = PlayerMovementComponent::from_descriptor(&rich_descriptor());

        // Snapshot the descriptor-owned (non-mutable) fields before the merge.
        let ground = component.ground_params.clone();
        let air = component.air.clone();
        let fall = component.fall.clone();
        let dash = component.dash.clone();
        let crouch = component.crouch.clone();
        let slide = component.slide.clone();
        let view_feel = component.view_feel.clone();
        let cos_walkable = component.cos_walkable;
        let standing_half_height = component.standing_half_height;
        let standing_eye_height = component.standing_eye_height;
        let stuck_stop_enabled = component.stuck_stop_enabled;
        let stuck_stop_threshold = component.stuck_stop_threshold;
        let coyote_ms = component.coyote_ms;
        let jump_buffer_ms = component.jump_buffer_ms;

        let wire = sample_wire_state();
        assert!(merge_wire_into_movement_state_checked(
            &mut component,
            &wire,
            |_| true
        ));

        // Mutable subset updated from the wire payload.
        assert!((component.velocity - Vec3::new(1.0, -2.0, 3.5)).length() < EPSILON);
        assert!(component.is_grounded());
        assert_eq!(component.air_jumps_remaining, 1);
        assert_eq!(component.air_dashes_remaining, 0);
        assert!((component.dash_cooldown_ms - 250.0).abs() < EPSILON);
        assert_eq!(component.air_ticks, 4);
        assert_eq!(
            component.movement_state,
            MovementState::Dash {
                elapsed_ms: 33.0,
                boost: Vec3::new(4.0, 0.0, -1.0),
            }
        );
        assert!((component.coyote_timer_ms - 12.0).abs() < EPSILON);
        assert!((component.jump_buffer_timer_ms - 8.0).abs() < EPSILON);
        assert!(component.jump_spent);
        assert!(component.swim_reentry_latched);
        assert!((component.capsule.half_height - 0.4).abs() < EPSILON);
        assert!((component.capsule.eye_height - 0.25).abs() < EPSILON);

        // Descriptor-owned fields untouched by the merge.
        assert_eq!(component.ground_params, ground);
        assert_eq!(component.air, air);
        assert_eq!(component.fall, fall);
        assert_eq!(component.dash, dash);
        assert_eq!(component.crouch, crouch);
        assert_eq!(component.slide, slide);
        assert_eq!(component.view_feel, view_feel);
        assert!((component.cos_walkable - cos_walkable).abs() < EPSILON);
        assert!((component.standing_half_height - standing_half_height).abs() < EPSILON);
        assert!((component.standing_eye_height - standing_eye_height).abs() < EPSILON);
        assert_eq!(component.stuck_stop_enabled, stuck_stop_enabled);
        assert!((component.stuck_stop_threshold - stuck_stop_threshold).abs() < EPSILON);
        assert!((component.coyote_ms - coyote_ms).abs() < EPSILON);
        assert!((component.jump_buffer_ms - jump_buffer_ms).abs() < EPSILON);
        // The standing reference dimensions are NOT the live capsule the wire wrote.
        assert!((component.standing_half_height - 0.8).abs() < EPSILON);
        assert!((component.standing_eye_height - 0.5).abs() < EPSILON);
    }

    #[test]
    fn checked_merge_rejects_unknown_ground_mover_without_mutating_component() {
        let mut component = PlayerMovementComponent::from_descriptor(&rich_descriptor());
        component.ground = GroundRef::World;
        let before = component.clone();
        let mut wire = sample_wire_state();
        wire.ground = WireGroundRef::Mover(99);

        let applied = merge_wire_into_movement_state_checked(&mut component, &wire, |mover_id| {
            mover_id == 42
        });

        assert!(!applied);
        assert_eq!(component.ground, before.ground);
        assert!((component.velocity - before.velocity).length() < EPSILON);
    }

    // A tuning rebuild that removes the vault block cannot finish a carried
    // vault; one that keeps it carries the vault on.
    #[test]
    fn a_tuning_rebuild_without_a_vault_block_drops_a_carried_vault() {
        let mut with_vault = rich_descriptor();
        with_vault.vault = Some(postretro_foundation::VaultParams {
            max_height: 1.6,
            swim_max_height: 0.9,
            duration_ms: 320.0,
            from: postretro_foundation::VaultEntry::default(),
            allow_fire: false,
        });
        let mut live = PlayerMovementComponent::from_descriptor(&with_vault);
        live.movement_state = MovementState::Vault {
            elapsed_ms: 32.0,
            target: Vec3::new(0.5, 2.0, 0.0),
            start_offset: Vec3::new(-0.9, -1.4, 0.0),
            mover: None,
            entry_speed: 3.0,
        };
        let mut kept = PlayerMovementComponent::from_descriptor(&with_vault);
        carry_live_tick_state(&mut kept, &live);
        assert_eq!(kept.movement_state, live.movement_state);
        let mut dropped = PlayerMovementComponent::from_descriptor(&rich_descriptor());
        carry_live_tick_state(&mut dropped, &live);
        assert_eq!(dropped.movement_state, MovementState::Normal);
    }

    // Regression: a tuning rebuild reset the local vault bar, so a dead pawn's
    // next reconcile replay could re-enter a vault.
    #[test]
    fn a_tuning_rebuild_keeps_the_vault_bar() {
        let mut live = PlayerMovementComponent::from_descriptor(&rich_descriptor());
        live.vault_barred = true;
        let mut rebuilt = PlayerMovementComponent::from_descriptor(&rich_descriptor());
        carry_live_tick_state(&mut rebuilt, &live);
        assert!(rebuilt.vault_barred);
    }

    // A vault onto a mover the client never loaded could not resolve its target;
    // the merge refuses it as it refuses an unknown ground mover.
    #[test]
    fn merge_refuses_a_vault_onto_an_unknown_mover() {
        let mut component = PlayerMovementComponent::from_descriptor(&rich_descriptor());
        let mut vaulting = component.clone();
        vaulting.movement_state = MovementState::Vault {
            elapsed_ms: 32.0,
            target: Vec3::new(0.5, 2.0, 0.0),
            start_offset: Vec3::new(-0.9, -1.4, 0.0),
            mover: Some(77),
            entry_speed: 3.0,
        };
        let wire = movement_state_to_wire(&vaulting, 0.0);
        assert!(!merge_wire_into_movement_state_checked(
            &mut component,
            &wire,
            |id| id != 77
        ));
        assert_eq!(component.movement_state, MovementState::Normal);
        assert!(merge_wire_into_movement_state_checked(
            &mut component,
            &wire,
            |id| id == 77
        ));
        assert_eq!(component.movement_state, vaulting.movement_state);
    }

    /// Per-variant `MovementState` round-trip (Normal/Dash/Crouching/Sliding/Swim/Vault)
    /// through the wire enum. Constructed from the source enum via an exhaustive list so
    /// a new variant must be added here to compile-cover it.
    #[test]
    fn movement_state_variants_round_trip_through_wire() {
        let variants = [
            MovementState::Normal,
            MovementState::Dash {
                elapsed_ms: 12.5,
                boost: Vec3::new(1.0, -2.0, 3.0),
            },
            MovementState::Crouching { eye_current: 0.9 },
            MovementState::Sliding {
                elapsed_ms: 18.0,
                boost: Vec3::new(4.0, 0.0, -2.0),
                eye_current: 0.75,
            },
            MovementState::Swim { fluid: 2 },
            MovementState::Vault {
                elapsed_ms: 48.0,
                target: Vec3::new(5.44, 1.22, -0.5),
                start_offset: Vec3::new(-0.84, -0.72, 0.1),
                mover: None,
                entry_speed: 7.0,
            },
            MovementState::Vault {
                elapsed_ms: 0.0,
                target: Vec3::new(0.5, 2.0, 0.0),
                start_offset: Vec3::new(-0.9, -1.4, 0.0),
                mover: Some(77),
                entry_speed: 0.0,
            },
        ];
        for state in variants {
            let wire = movement_state_enum_to_wire(state);
            let rebuilt = wire_to_movement_state_enum(wire);
            assert_eq!(rebuilt, state, "movement state must round-trip: {state:?}");
        }
    }
}
