// Binary orchestration exercised without a window or GPU.
// See: context/lib/networking.md §Combat authority · context/lib/testing_guide.md
use super::{ClientWeaponFrame, PredictedStep};
#[path = "fire_kick_tests.rs"]
mod fire_kick_tests;
#[path = "life_state_tests.rs"]
mod life_state_tests;
#[path = "melee_press_tests.rs"]
mod melee_press_tests;
use crate::{sim, weapon};
use glam::Vec3;
use postretro_entities::components::{
    health::HealthComponent,
    inventory::{Inventory, WIELDABLE_SLOT_CAPACITY},
    weapon::WeaponComponent,
};
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{
    ActivationLane, ActivationToken, HealthDescriptor, PlayerMovementComponent, WeaponDescriptor,
    WeaponPlacementDescriptor,
};

fn fixture(primary: serde_json::Value, projectile: bool) -> (EntityRegistry, EntityId, EntityId) {
    fixture_with_resource(primary, projectile, None, None)
}
fn fixture_with_resource(
    primary: serde_json::Value,
    projectile: bool,
    ammo: Option<serde_json::Value>,
    heat: Option<serde_json::Value>,
) -> (EntityRegistry, EntityId, EntityId) {
    let mut raw = serde_json::json!({"damage":5.0,"range":20.0,"resolution":"hitscan","primary":primary,"bloomPerShotDegrees":2.0,"bloomMaxDegrees":20.0});
    if projectile {
        raw["resolution"] = serde_json::json!("projectile");
        raw["projectile"] = serde_json::json!({"speed":4.0,"radius":0.1,"lifetimeMs":60000.0,"visual":{"body":{"kind":"sprite","sprite":"sprites/projectiles/plasma.png","size":0.2}}});
    }
    if let Some(ammo) = ammo {
        raw["ammo"] = ammo;
    }
    if let Some(heat) = heat {
        raw["heat"] = heat;
    }
    let descriptor: WeaponDescriptor = serde_json::from_value(raw).unwrap();
    let mut registry = EntityRegistry::new();
    let pawn = registry.spawn(Transform::default());
    registry
        .set_component(
            pawn,
            PlayerMovementComponent::from_descriptor(&crate::tests::minimal_player_descriptor()),
        )
        .unwrap();
    registry
        .set_component(
            pawn,
            HealthComponent::from_descriptor(&HealthDescriptor {
                max: 100.0,
                hitbox: None,
                zone_multipliers: Default::default(),
                ..Default::default()
            }),
        )
        .unwrap();
    let weapon = registry.spawn(Transform::default());
    registry
        .set_component(weapon, WeaponComponent::from_descriptor(&descriptor))
        .unwrap();
    let mut inventory = Inventory::default();
    inventory.wieldables[0] = Some(weapon);
    registry.set_component(pawn, inventory).unwrap();
    (registry, pawn, weapon)
}
fn command(pressed: bool, active: bool) -> sim::SimCommand {
    let mut command = crate::build_sim_command(
        &crate::input::ActionSnapshot::neutral(),
        &crate::camera::Camera::new(Vec3::ZERO, 0.0, 0.0),
        crate::sim_intents::SimIntents::default(),
    );
    command.fire_button = weapon::FireButtonState { pressed, active };
    command
}
fn predict(
    frame: &mut ClientWeaponFrame,
    registry: &mut EntityRegistry,
    command: &mut sim::SimCommand,
    tick: u32,
) {
    let shared = std::rc::Rc::new(std::cell::RefCell::new(std::mem::replace(
        registry,
        EntityRegistry::new(),
    )));
    let pawn = shared.borrow().local_player_movement_pawn();
    sim::simulate_client_wieldable_tick(
        shared.clone(),
        &crate::collision::CollisionWorld::new(),
        &crate::scripting_systems::hit_zones::HitZoneStore::new(),
        pawn,
        false,
        command.select_slot,
        command.fire_button,
        command.reload,
        0.0,
        1.0 / 60.0,
        postretro_entities::components::weapon_speed::NEUTRAL_WEAPON_SPEED,
    );
    *registry = std::rc::Rc::try_unwrap(shared)
        .unwrap_or_else(|_| panic!("equip released registry handle"))
        .into_inner();
    frame.predict(
        registry,
        command,
        tick,
        77,
        1000.0 / 60.0,
        WeaponPlacementDescriptor::default(),
        &Default::default(),
        false,
    );
}

fn presented_catchup_app(projectile: bool) -> crate::App {
    let action = serde_json::json!({"trigger":"press","recoveryMs":50.0,"steps":[{"kind":"shot"},{"kind":"wait","durationMs":16.0},{"kind":"shot"},{"kind":"wait","durationMs":16.0},{"kind":"shot"}]});
    let (mut registry, _, weapon_id) = fixture(action, projectile);
    if let Ok(postretro_entities::ComponentValue::Weapon(component)) =
        registry.get_component_value_mut(weapon_id, postretro_entities::ComponentKind::Weapon)
    {
        // This fixture isolates the camera choice, rather than bloom dispersion.
        component.bloom_per_shot_degrees = 0.0;
        component.bloom_max_degrees = 0.0;
    }
    let mut frame = ClientWeaponFrame::default();
    predict(&mut frame, &mut registry, &mut command(true, true), 10);
    for tick in 11..15 {
        predict(&mut frame, &mut registry, &mut command(false, false), tick);
    }
    assert_eq!(frame.due.len(), 3);
    let mut app = crate::startup::lifecycle::tests::test_app();
    let session = app.session.as_mut().unwrap();
    *session.scripting.script_ctx.registry.borrow_mut() = registry;
    // No polling or handshake is needed: this exercises the connected App lane.
    session.net_endpoint = crate::netcode::NetEndpoint::from_role(
        &crate::netcode::NetRole::Connect {
            addr: std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 1)),
        },
        None,
    )
    .unwrap();
    app.client_weapon = frame;
    app
}

fn half_tick_presented_eye(app: &mut crate::App, previous: Vec3, current: Vec3) -> f32 {
    use crate::frame_timing::{FrameTiming, InterpolableState};
    use std::time::Duration;

    app.camera.position = current;
    app.frame_timing = FrameTiming::new(InterpolableState::new(previous));
    app.frame_timing.tick_duration = Duration::from_millis(16);
    app.frame_timing.push_state(InterpolableState::new(current));
    let frame = app.frame_timing.accumulate(Duration::from_millis(8));
    assert_eq!(frame.ticks, 0);
    frame.alpha
}

fn assert_catchup_uses_presented_aim(app: &mut crate::App, alpha: f32, projectile: bool) {
    let aim = app.presented_aim_pose(alpha);
    // Use the same pose adapter and eye assembly as the actual render stage.
    // No copied interpolation/yaw formula supplies the expected ray.
    let rendered = crate::frame_eye::assemble_frame_eye(
        aim.frame_eye_inputs(
            app.camera.aspect(),
            crate::camera::HFOV,
            None,
            &[],
            0.0,
            1.0,
        ),
        crate::frame_eye::ViewFeelTracking {
            state: &mut app.view_feel_state,
            followed_pawn: &mut app.view_feel_followed_pawn,
            descriptor: &mut app.view_feel_descriptor,
        },
    )
    .camera;
    let (tick_eye, tick_direction) = app.camera.aim_ray();
    assert!(
        tick_eye.distance(rendered.eye_position) > 0.05
            || tick_direction.distance(rendered.forward) > 0.05,
        "the settled camera must differ enough to expose the old selection"
    );
    let ctx = app.session.as_ref().unwrap().scripting.script_ctx.clone();
    let target = {
        let mut registry = ctx.registry.borrow_mut();
        let target = registry.spawn(Transform {
            position: rendered.eye_position + rendered.forward * 5.0,
            ..Default::default()
        });
        registry
            .set_component(
                target,
                HealthComponent::from_descriptor(
                    &serde_json::from_value(serde_json::json!({
                        "max":100.0,"hitbox":{"halfExtents":[0.025,0.025,0.025]}
                    }))
                    .unwrap(),
                ),
            )
            .unwrap();
        target
    };
    let mut emissions = Vec::new();
    // Exercise the actual App drain, correction, resolution and launch seam.
    app.run_client_fire_path_post_loop(0.0, 0.0, aim, &mut emissions);
    assert!(app.client_weapon.due.is_empty());
    assert_eq!(app.client_fire_resolutions.len(), 3);
    for resolution in &app.client_fire_resolutions {
        if projectile {
            let launch = resolution.projectile_launch.as_ref().unwrap();
            assert!(launch.origin.distance(rendered.eye_position) < 1.0e-5);
            assert!(launch.direction.distance(rendered.forward) < 1.0e-5);
        } else {
            assert_eq!(resolution.hits.len(), 1);
            assert_eq!(resolution.hits[0].target, target);
        }
    }
    app.run_client_fire_path_post_loop(0.0, 0.0, aim, &mut emissions);
    assert!(
        app.client_fire_resolutions.is_empty(),
        "due shots drain once"
    );
}

// Regression: catch-up shots started at the latest tick eye rather than the interpolated view.
#[test]
fn client_weapon_catchup_uses_fractional_presented_eye_in_app_resolver() {
    for projectile in [false, true] {
        let mut app = presented_catchup_app(projectile);
        let alpha =
            half_tick_presented_eye(&mut app, Vec3::new(0.0, 1.7, 0.0), Vec3::new(0.2, 1.7, 0.0));
        assert_catchup_uses_presented_aim(&mut app, alpha, projectile);
    }
}

// Regression: shot direction omitted the rotating mover's displayed fractional yaw carry.
#[test]
fn client_weapon_catchup_uses_presented_mover_yaw_in_app_resolver() {
    for projectile in [false, true] {
        let mut app = presented_catchup_app(projectile);
        let eye = Vec3::new(0.0, 1.7, 0.0);
        let alpha = half_tick_presented_eye(&mut app, eye, eye);
        app.camera.yaw = 0.3;
        app.mover_yaw_carry_ground = postretro_foundation::GroundRef::Mover(7);
        app.kinematic_mover_tick_states.publish(
            7,
            crate::kinematic_mover::MoverTickState {
                entity: EntityId::from_raw(0),
                transform: Transform::default(),
                linear_velocity: Vec3::ZERO,
                tick_delta: Vec3::ZERO,
                angular_velocity: Vec3::Y,
                tick_rotation_delta: glam::Quat::from_rotation_y(0.4),
                carry_yaw: true,
                tick_dt: 1.0 / 60.0,
            },
        );
        assert_catchup_uses_presented_aim(&mut app, alpha, projectile);
    }
}

#[test]
fn client_weapon_catchup_resolves_every_due_ordinal_at_rendered_pose() {
    let action = serde_json::json!({"trigger":"press","recoveryMs":50.0,"steps":[{"kind":"shot"},{"kind":"wait","durationMs":16.0},{"kind":"shot"},{"kind":"wait","durationMs":16.0},{"kind":"shot"}]});
    for projectile in [false, true] {
        let (mut registry, pawn, weapon_id) = fixture(action.clone(), projectile);
        let mut frame = ClientWeaponFrame::default();
        let mut first = command(true, true);
        predict(&mut frame, &mut registry, &mut first, 10);
        for tick in 11..15 {
            predict(&mut frame, &mut registry, &mut command(false, false), tick);
        }
        assert_eq!(frame.due.len(), 3);
        assert_eq!(
            frame
                .due
                .iter()
                .map(|q| q.shot.activation.shot_id.ordinal)
                .collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(
            registry
                .get_component::<WeaponComponent>(weapon_id)
                .unwrap()
                .shells_fired,
            3
        );
        if !projectile {
            assert_eq!(
                frame
                    .due
                    .iter()
                    .map(|q| q.shot.activation.bloom_degrees)
                    .collect::<Vec<_>>(),
                vec![0.0, 2.0, 4.0]
            );
        }
        let target = registry.spawn(Transform {
            position: Vec3::new(2.0, 0.0, -5.0),
            ..Default::default()
        });
        registry
            .set_component(
                target,
                HealthComponent::from_descriptor(
                    &serde_json::from_value(
                        serde_json::json!({"max":100.0,"hitbox":{"halfExtents":[0.5,0.5,0.5]}}),
                    )
                    .unwrap(),
                ),
            )
            .unwrap();
        for queued in frame.due {
            let resolution = weapon::resolve_client_shot(
                Some(pawn),
                queued.component,
                &queued.pellet_salt,
                0,
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::NEG_Z,
                &queued.placement,
                &crate::collision::moving::CombinedCollisionWorld::static_only(
                    &crate::collision::CollisionWorld::new(),
                    crate::collision::MovingBody::Nobody,
                ),
                postretro_collision::EnvironmentView::level_only(0.0),
                &registry,
                &crate::scripting_systems::hit_zones::HitZoneStore::new(),
                postretro_entities::LiveFriendlyFire::engine_defaults(),
                0.0,
                queued.shot,
            );
            if projectile {
                assert!(resolution.projectile_launch.is_some());
            } else {
                assert_eq!(resolution.hits[0].target, target);
            }
        }
        assert_eq!(
            registry
                .get_component::<WeaponComponent>(weapon_id)
                .unwrap()
                .shells_fired,
            3,
            "spatial resolution cannot reserve again"
        );
    }
}
#[test]
fn client_weapon_hold_restarts_are_attached_to_real_commands() {
    let (mut registry, _, _) = fixture(
        serde_json::json!({"trigger":"hold","recoveryMs":16.0,"steps":[{"kind":"shot"}]}),
        false,
    );
    let mut frame = ClientWeaponFrame::default();
    let mut requests = Vec::new();
    for tick in 0..5 {
        let mut command = command(tick == 0, true);
        predict(&mut frame, &mut registry, &mut command, tick);
        if let Some(token) = command.activation.initiation {
            assert_eq!(token.start_tick, tick);
            requests.push(token);
        }
    }
    assert!(requests.len() >= 2);
    assert_eq!(
        requests.len(),
        frame.due.len(),
        "every held restart has a transmitted initiation"
    );
}
#[test]
fn client_weapon_zero_tick_suspend_refocus_then_fixed_cancel_produces_no_shot() {
    let (mut registry, _, id) = fixture(
        serde_json::json!({"trigger":"press","recoveryMs":16.0,"charge":{"minMs":0.0,"fullMs":100.0},"steps":[{"kind":"shot"}]}),
        false,
    );
    let mut frame = ClientWeaponFrame::default();
    let mut capture = crate::input::ActivationInputCapture::default();
    let edge = crate::input::ActionSnapshot::with_button_state(
        crate::input::Action::Shoot,
        crate::input::ButtonState::Pressed,
    );
    capture.observe(&edge);
    let mut start = command(true, true);
    start.activation = capture.command(8);
    predict(&mut frame, &mut registry, &mut start, 8);
    let token = start.activation.initiation.unwrap();
    capture.set_active(Some(token));
    let before = *registry
        .get_component::<WeaponComponent>(id)
        .unwrap()
        .state
        .activation_cursor()
        .as_ref()
        .unwrap();
    frame.suspend(&registry, &mut capture);
    assert_eq!(
        *registry
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .state
            .activation_cursor()
            .as_ref()
            .unwrap(),
        before,
        "no semantic advance on zero-tick frames"
    );
    let mut next = command(false, false);
    next.activation = capture.command(9);
    predict(&mut frame, &mut registry, &mut next, 9);
    assert_eq!(next.activation.cancel, Some(token));
    assert!(frame.due.is_empty());
    assert!(frame.suppressed.is_none());
    assert!(
        registry
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .state
            .activation_cursor()
            .is_none()
    );
}
#[test]
fn client_weapon_outcomes_require_token_host_identity_and_captured_instance() {
    use postretro_net::wire::{ActivationOutcome as O, NetworkId, WireActivationToken};
    let (mut registry, pawn, weapon) = fixture(
        serde_json::json!({"trigger":"press","recoveryMs":50.0,"steps":[{"kind":"shot"}]}),
        false,
    );
    let token = ActivationToken {
        start_tick: 10,
        lane: ActivationLane::Primary,
    };
    let wire = WireActivationToken {
        start_tick: 10,
        lane: 0,
    };
    let mut frame = ClientWeaponFrame::default();
    frame.records.request(token, weapon);
    let accepted = O::ExecutionAccepted {
        token: wire,
        weapon: NetworkId(991),
        charge_millionths: 500000,
        recovery_ticks: 4,
    };
    assert!(
        frame.records.outcome(&mut registry, accepted).is_none(),
        "execution cannot precede bound acceptance"
    );
    frame.records.outcome(
        &mut registry,
        O::InitiationAccepted {
            token: wire,
            weapon: NetworkId(991),
            host_tick: 0,
        },
    );
    assert!(
        frame
            .records
            .outcome(
                &mut registry,
                O::ExecutionAccepted {
                    token: wire,
                    weapon: NetworkId(992),
                    charge_millionths: 500000,
                    recovery_ticks: 4
                }
            )
            .is_none()
    );
    assert_eq!(
        frame
            .records
            .outcome(&mut registry, accepted)
            .unwrap()
            .weapon,
        weapon
    );
    let replacement = registry.spawn(Transform::default());
    let (replacement_registry, _, source_weapon) = fixture(
        serde_json::json!({"trigger":"press","recoveryMs":900.0,"steps":[
            {"kind":"shot"},{"kind":"wait","durationMs":100},{"kind":"shot"}
        ]}),
        false,
    );
    registry
        .set_component(
            replacement,
            replacement_registry
                .get_component::<WeaponComponent>(source_weapon)
                .unwrap()
                .clone(),
        )
        .unwrap();
    let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
    inventory.wieldables[1] = Some(replacement);
    inventory.active_slot = 1;
    registry.set_component(pawn, inventory).unwrap();
    let mut replacement_input = command(true, true);
    predict(&mut frame, &mut registry, &mut replacement_input, 30);
    if let postretro_entities::ComponentValue::Weapon(component) = registry
        .get_component_value_mut(replacement, postretro_entities::ComponentKind::Weapon)
        .unwrap()
    {
        component.cooldown_remaining_ms = 876.0;
    }
    let before = registry
        .get_component::<WeaponComponent>(replacement)
        .unwrap()
        .clone();
    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .active_wieldable(),
        Some(replacement)
    );
    assert_eq!(
        before.state.activation_cursor().unwrap().token.start_tick,
        30
    );
    assert_ne!(weapon, replacement);
    let old_cancel = O::Cancelled {
        token: wire,
        weapon: NetworkId(991),
        recovery_ticks: 3,
    };
    // A's own countdown outlasts the host's remaining recovery, which may only
    // shorten it; the 50 ms below therefore shows the outcome reached A.
    let postretro_entities::ComponentValue::Weapon(component) = registry
        .get_component_value_mut(weapon, postretro_entities::ComponentKind::Weapon)
        .expect("weapon A stays live")
    else {
        panic!("weapon A holds a weapon component");
    };
    component.cooldown_remaining_ms = 400.0;
    let effect = frame
        .records
        .outcome(&mut registry, old_cancel)
        .expect("a live captured instance still receives its correctly bound outcome");
    assert_eq!(effect.weapon, weapon);
    assert!(
        (registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .cooldown_remaining_ms
            - 50.0)
            .abs()
            < 0.001
    );
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(replacement)
            .unwrap(),
        &before,
        "the active B instance cannot receive A's cancellation or recovery"
    );

    registry.despawn(weapon).unwrap();
    let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
    inventory.wieldables[0] = Some(replacement);
    inventory.wieldables[1] = None;
    inventory.active_slot = 0;
    registry.set_component(pawn, inventory).unwrap();
    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .active_wieldable(),
        Some(replacement)
    );
    assert!(
        frame
            .records
            .outcome(
                &mut registry,
                O::Cancelled {
                    token: wire,
                    weapon: NetworkId(991),
                    recovery_ticks: 3
                }
            )
            .is_none(),
        "current/reused slot cannot redirect an old correction"
    );
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(replacement)
            .unwrap(),
        &before,
        "reused active slot B keeps its live cursor and recovery after old A feedback"
    );
}

#[test]
fn client_weapon_hidden_stale_resource_flights_still_contact_after_history_eviction() {
    use weapon::{ClientPullPresentation, SlotSample};
    let resources = [
        (
            Some(
                serde_json::json!({"resource":{"kind":"resource","name":"bullets_test"},"magazine":10,"reserve":10,"reloadMs":100}),
            ),
            None,
            weapon::ReplicatedWeaponProjection {
                magazine: Some(SlotSample {
                    slot: 0,
                    value: Some(0.0),
                }),
                reload_active: Some(SlotSample {
                    slot: 0,
                    value: false,
                }),
                ..Default::default()
            },
            ClientPullPresentation::DryFire,
        ),
        (
            Some(
                serde_json::json!({"resource":{"kind":"resource","name":"plasma"},"costPerShot":5}),
            ),
            None,
            weapon::ReplicatedWeaponProjection {
                reserve: Some(SlotSample {
                    slot: 0,
                    value: Some(0.0),
                }),
                ..Default::default()
            },
            ClientPullPresentation::DryFire,
        ),
        (
            None,
            Some(serde_json::json!({"perShot":5.0,"overheatAt":100.0,"coolPerSecond":10.0})),
            weapon::ReplicatedWeaponProjection {
                overheated: Some(SlotSample {
                    slot: 0,
                    value: true,
                }),
                ..Default::default()
            },
            ClientPullPresentation::Silent,
        ),
    ];
    for (ammo, heat, projection, expected) in resources {
        for visible in [false, true] {
            let (mut registry, pawn, weapon_id) = fixture_with_resource(
                serde_json::json!({"trigger":"press","recoveryMs":50.0,"steps":[{"kind":"shot"}]}),
                true,
                ammo.clone(),
                heat.clone(),
            );
            let target = registry.spawn(Transform {
                position: Vec3::new(0.0, 0.0, -2.0),
                ..Default::default()
            });
            registry
                .set_component(
                    target,
                    HealthComponent::from_descriptor(
                        &serde_json::from_value(
                            serde_json::json!({"max":100.0,"hitbox":{"halfExtents":[0.2,0.2,0.2]}}),
                        )
                        .unwrap(),
                    ),
                )
                .unwrap();
            let mut frame = ClientWeaponFrame::default();
            frame.predict(
                &mut registry,
                &mut command(true, true),
                9,
                77,
                1000.0 / 60.0,
                WeaponPlacementDescriptor::default(),
                &projection,
                false,
            );
            let queued = frame.due.pop().unwrap();
            assert_eq!(queued.presentation, expected);
            let shot_id = queued.shot.activation.shot_id;
            let result = weapon::resolve_client_shot(
                Some(pawn),
                queued.component,
                &queued.pellet_salt,
                0,
                Vec3::ZERO,
                Vec3::NEG_Z,
                &queued.placement,
                &crate::collision::moving::CombinedCollisionWorld::static_only(
                    &crate::collision::CollisionWorld::new(),
                    crate::collision::MovingBody::Nobody,
                ),
                postretro_collision::EnvironmentView::level_only(0.0),
                &registry,
                &crate::scripting_systems::hit_zones::HitZoneStore::new(),
                postretro_entities::LiveFriendlyFire::engine_defaults(),
                0.0,
                queued.shot,
            );
            let launch = result.projectile_launch.unwrap();
            assert!(weapon::client_pull_effects(expected, true, false).spawn_projectile);
            let projectile = sim::spawn_projectile(
                &mut registry,
                pawn,
                weapon_id,
                launch,
                Some(shot_id),
                sim::ProjectileSource::default(),
            )
            .unwrap();
            sim::set_predicted_projectile_visible(&mut registry, projectile, visible);
            // Bounded reconciliation history can evict this activation while its flight lives.
            for tick in 10..80 {
                let token = ActivationToken {
                    start_tick: tick,
                    lane: ActivationLane::Primary,
                };
                frame.records.request(token, weapon_id);
                frame.records.local_terminal(token);
            }
            let registry = std::rc::Rc::new(std::cell::RefCell::new(registry));
            let mut resolutions = Vec::new();
            for _ in 0..3 {
                sim::advance_predicted(
                    &registry,
                    postretro_entities::LiveFriendlyFire::engine_defaults(),
                    &postretro_physics::collision::moving::CombinedCollisionWorld::static_only(
                        &crate::collision::CollisionWorld::new(),
                        postretro_physics::collision::MovingBody::Nobody,
                    ),
                    &crate::scripting_systems::hit_zones::HitZoneStore::new(),
                    0.0,
                    0.25,
                    &mut |event| resolutions.push(event),
                );
            }
            assert!(
                matches!(&resolutions[..],[sim::PredictedProjectileResolution::Impact {shot_id:id,impact,visible:permission,..}] if *id==shot_id && impact.target==Some(target) && *permission==visible),
                "semantic contact and original visibility survive eviction"
            );
            assert!(!registry.borrow().exists(projectile));
            assert_eq!(
                registry
                    .borrow()
                    .get_component::<HealthComponent>(target)
                    .unwrap()
                    .current,
                100.0,
                "client declaration does not apply authoritative damage"
            );
        }
    }
}

#[test]
fn client_weapon_charge_correction_uses_frozen_zero_scale_and_preserves_live_flight() {
    use postretro_entities::components::{
        projectile::ProjectileComponent, sprite_visual::SpriteVisual,
    };
    use postretro_foundation::{
        ActivationRelease, ActivationStepDescriptor, IrNode, IrValue, NumberOrIr,
    };
    use postretro_net::wire::{ActivationOutcome as O, NetworkId, WireActivationToken};
    fn scale(multiplier: f32, plus_one: bool) -> NumberOrIr {
        let times = IrNode::Mul {
            a: Box::new(IrNode::Input {
                name: "charge".into(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(multiplier),
            }),
        };
        NumberOrIr::Ir(if plus_one {
            IrNode::Add {
                a: Box::new(times),
                b: Box::new(IrNode::Const {
                    value: IrValue::Number(1.0),
                }),
            }
        } else {
            times
        })
    }
    let (mut registry, pawn, weapon_id) = fixture(
        serde_json::json!({"trigger":"press","recoveryMs":50.0,"charge":{"minMs":0,"fullMs":32},"steps":[{"kind":"shot"}]}),
        true,
    );
    let mut component = registry
        .get_component::<WeaponComponent>(weapon_id)
        .unwrap()
        .clone();
    component.sounds = Some(std::sync::Arc::new(postretro_foundation::WeaponSounds {
        impact: Some("sfx/original_hit".into()),
        ..Default::default()
    }));
    let ActivationStepDescriptor::Shot { scale: axes } =
        &mut std::sync::Arc::make_mut(&mut component.primary).steps[0]
    else {
        unreachable!()
    };
    axes.damage = scale(6.0, false);
    axes.range = scale(3.0, true);
    axes.projectile_speed = scale(3.0, true);
    axes.projectile_radius = scale(2.0, true);
    axes.projectile_size = scale(5.0, true);
    component.activation_programs =
        postretro_foundation::WeaponActivationPrograms::install(&component.primary, None);
    registry.set_component(weapon_id, component).unwrap();
    let token = ActivationToken {
        start_tick: 5,
        lane: ActivationLane::Primary,
    };
    let mut start = command(true, true);
    start.activation = postretro_foundation::ActivationInput {
        initiation: Some(token),
        release: Some(ActivationRelease {
            token,
            release_tick: 5,
        }),
        cancel: None,
        ..Default::default()
    };
    let mut frame = ClientWeaponFrame::default();
    predict(&mut frame, &mut registry, &mut start, 5);
    let queued = frame.due.pop().unwrap();
    assert_eq!(queued.shot.activation.values.damage, 0.0);
    let frozen = queued.shot.clone();
    let launch = weapon::resolve_client_shot(
        Some(pawn),
        queued.component,
        &queued.pellet_salt,
        0,
        Vec3::ZERO,
        Vec3::NEG_Z,
        &queued.placement,
        &crate::collision::moving::CombinedCollisionWorld::static_only(
            &crate::collision::CollisionWorld::new(),
            crate::collision::MovingBody::Nobody,
        ),
        postretro_collision::EnvironmentView::level_only(0.0),
        &registry,
        &crate::scripting_systems::hit_zones::HitZoneStore::new(),
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        0.0,
        queued.shot,
    )
    .projectile_launch
    .unwrap();
    let projectile = sim::spawn_projectile(
        &mut registry,
        pawn,
        weapon_id,
        launch,
        Some(frozen.activation.shot_id),
        sim::ProjectileSource::default(),
    )
    .unwrap();
    let mut flight = registry
        .get_component::<ProjectileComponent>(projectile)
        .unwrap()
        .clone();
    flight.remaining_range -= 3.0;
    registry.set_component(projectile, flight).unwrap();
    let mut pose = *registry.get_component::<Transform>(projectile).unwrap();
    pose.position = Vec3::new(0.0, 0.0, -3.0);
    registry.set_component(projectile, pose).unwrap();
    let replacement:WeaponDescriptor=serde_json::from_value(serde_json::json!({"damage":99.0,"range":99.0,"resolution":"hitscan","primary":{"trigger":"press","recoveryMs":500.0,"steps":[{"kind":"shot"}]},"sounds":{"impact":"sfx/replacement_hit"}})).unwrap();
    let mut current = registry
        .get_component::<WeaponComponent>(weapon_id)
        .unwrap()
        .clone();
    current.refresh_from_descriptor(&replacement);
    registry.set_component(weapon_id, current).unwrap();
    let wire = WireActivationToken {
        start_tick: 5,
        lane: 0,
    };
    frame.records.outcome(
        &mut registry,
        O::InitiationAccepted {
            token: wire,
            weapon: NetworkId(999),
            host_tick: 0,
        },
    );
    let accepted = O::ExecutionAccepted {
        token: wire,
        weapon: NetworkId(999),
        charge_millionths: 500000,
        recovery_ticks: 3,
    };
    assert!(frame.records.outcome(&mut registry, accepted).is_some());
    let flight = registry
        .get_component::<ProjectileComponent>(projectile)
        .unwrap();
    assert_eq!(flight.damage, 15.0);
    assert_eq!(flight.speed, 10.0);
    assert_eq!(flight.radius, 0.2);
    assert_eq!(flight.remaining_range, 47.0);
    assert_eq!(
        flight.source_sounds.as_ref().unwrap().impact.as_deref(),
        Some("sfx/original_hit")
    );
    assert!(
        (registry
            .get_component::<SpriteVisual>(projectile)
            .unwrap()
            .size
            - 0.7)
            .abs()
            < 1e-6
    );
    assert_eq!(
        *registry.get_component::<Transform>(projectile).unwrap(),
        pose
    );
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(weapon_id)
            .unwrap()
            .damage,
        99.0
    );
    registry.despawn(projectile).unwrap();
    let count = registry
        .iter_with_kind(postretro_entities::ComponentKind::Projectile)
        .count();
    frame.records.outcome(&mut registry, accepted);
    assert_eq!(
        registry
            .iter_with_kind(postretro_entities::ComponentKind::Projectile)
            .count(),
        count,
        "correction cannot resurrect a resolved projectile"
    );
}

#[test]
fn client_weapon_equip_pass_preserves_reload_latch_and_newer_recovery_after_old_rejection() {
    use postretro_net::wire::{ActivationOutcome as O, WireActivationToken};
    let (mut registry, _, id) = fixture(
        serde_json::json!({"trigger":"hold","recoveryMs":50.0,"steps":[{"kind":"shot"}]}),
        false,
    );
    let mut frame = ClientWeaponFrame::default();
    let mut predicted = weapon::ClientPredictedShots::new();
    let mut first = command(true, true);
    predict(&mut frame, &mut registry, &mut first, 0);
    let a = frame.due.pop().unwrap();
    let resolution = weapon::ClientFireResolution {
        client_tick: 0,
        hits: vec![],
        world_contacts: vec![],
        fluid_splashes: Vec::new(),
        projectile_launch: None,
    };
    predicted.predict(
        a.shot.activation.shot_id,
        id,
        &resolution,
        a.cooldown_before,
        a.cooldown_after,
        a.presentation,
    );
    for tick in 1..8 {
        let mut next = command(false, true);
        predict(&mut frame, &mut registry, &mut next, tick);
        if !frame.due.is_empty() {
            break;
        }
    }
    let b = frame
        .due
        .pop()
        .expect("later held restart advances after equip pass");
    assert_ne!(
        a.shot.activation.shot_id.start_tick,
        b.shot.activation.shot_id.start_tick
    );
    predicted.predict(
        b.shot.activation.shot_id,
        id,
        &resolution,
        b.cooldown_before,
        b.cooldown_after,
        b.presentation,
    );
    let before = registry
        .get_component::<WeaponComponent>(id)
        .unwrap()
        .cooldown_remaining_ms;
    let mut stale = postretro_entities::SlotTable::new();
    stale.get_mut("player.weaponCooldownMs").unwrap().value =
        Some(postretro_entities::SlotValue::Number(0.0));
    assert!(!crate::reconcile_client_weapon_cooldown_from_slot_table(
        &mut predicted,
        &mut registry,
        &stale,
        Some(0)
    ));
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .cooldown_remaining_ms,
        before,
        "slot-only snapshot cannot rewrite predicted B recovery"
    );
    let effect = frame
        .records
        .outcome(
            &mut registry,
            O::InitiationRejected {
                token: WireActivationToken {
                    start_tick: a.shot.activation.shot_id.start_tick,
                    lane: 0,
                },
                recovery_ticks: 0,
            },
        )
        .unwrap();
    assert!(effect.recovery_ms.is_none());
    predicted.apply_verdict(&mut registry, a.shot.activation.shot_id, false, false);
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .cooldown_remaining_ms,
        before,
        "old shot rejection cannot rewind B recovery"
    );
    let mut reload = command(false, false);
    reload.reload = true;
    predict(&mut frame, &mut registry, &mut reload, 20);
    assert!(
        registry
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .reload_press_consumed
    );
    let mut held = command(false, false);
    held.reload = true;
    predict(&mut frame, &mut registry, &mut held, 21);
    assert!(
        registry
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .reload_press_consumed,
        "neutral equip cannot reset held reload"
    );
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .last_activation_tick,
        Some(21)
    );
}

#[test]
fn client_weapon_equip_then_prediction_preserves_real_charge_release() {
    let (mut registry, _, id) = fixture(
        serde_json::json!({"trigger":"press","recoveryMs":50.0,"charge":{"minMs":16,"fullMs":48},"steps":[{"kind":"shot"}]}),
        false,
    );
    let mut frame = ClientWeaponFrame::default();
    let mut first = command(true, true);
    predict(&mut frame, &mut registry, &mut first, 10);
    let token = first.activation.initiation.unwrap();
    for tick in 11..13 {
        predict(&mut frame, &mut registry, &mut command(false, true), tick);
        assert!(frame.due.is_empty());
    }
    let mut release = command(false, false);
    release.activation.release = Some(postretro_foundation::ActivationRelease {
        token,
        release_tick: 13,
    });
    predict(&mut frame, &mut registry, &mut release, 13);
    assert_eq!(frame.due.len(), 1);
    assert_eq!(frame.due[0].shot.activation.charge, 1.0);
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .last_activation_tick,
        Some(13)
    );
}

#[test]
fn client_weapon_owner_death_projection_clears_charge_hud_without_a_tick() {
    let (mut registry, pawn, id) = fixture(
        serde_json::json!({"trigger":"press","recoveryMs":50,"charge":{"minMs":0,"fullMs":100},"steps":[{"kind":"shot"}]}),
        false,
    );
    let mut frame = ClientWeaponFrame::default();
    let mut first = command(true, true);
    predict(&mut frame, &mut registry, &mut first, 10);
    let token = first.activation.initiation.unwrap();
    let mut capture = crate::input::ActivationInputCapture::default();
    capture.set_active(Some(token));
    let ctx = postretro_entities::ctx::ScriptCtx::new();
    *ctx.registry.borrow_mut() = registry;
    let mut publisher =
        crate::scripting_systems::ui_proxy::PlayerHudStatePublisher::new(ctx.clone());
    publisher.tick_for_role_and_report_sampled_weapon(true, None);
    assert_eq!(
        ctx.slot_table
            .borrow()
            .get("player.weaponCharging")
            .unwrap()
            .value,
        Some(postretro_entities::SlotValue::Boolean(true))
    );
    ctx.slot_table
        .borrow_mut()
        .get_mut("player.health")
        .unwrap()
        .value = Some(postretro_entities::SlotValue::Number(0.0));
    let clock = ctx
        .registry
        .borrow()
        .get_component::<WeaponComponent>(id)
        .unwrap()
        .activation_clock;
    assert!(!frame.apply_owner_liveness(
        &mut ctx.registry.borrow_mut(),
        &ctx.slot_table.borrow(),
        &mut capture
    ));
    publisher.tick_for_role_and_report_sampled_weapon(true, None);
    assert_eq!(
        ctx.slot_table
            .borrow()
            .get("player.weaponCharging")
            .unwrap()
            .value,
        Some(postretro_entities::SlotValue::Boolean(false))
    );
    assert_eq!(
        ctx.slot_table
            .borrow()
            .get("player.weaponChargeProgress")
            .unwrap()
            .value,
        Some(postretro_entities::SlotValue::Number(0.0))
    );
    assert_eq!(
        ctx.registry
            .borrow()
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .activation_clock,
        clock
    );
    assert_eq!(
        ctx.registry
            .borrow()
            .get_component::<HealthComponent>(pawn)
            .unwrap()
            .current,
        100.0,
        "owner projection does not replace local health authority"
    );
    assert!(
        ctx.registry
            .borrow()
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .state
            .activation_cursor()
            .is_none()
    );
    let mut edges = crate::input::ActionSnapshot::with_button_state(
        crate::input::Action::Shoot,
        crate::input::ButtonState::Pressed,
    );
    capture.observe(&edges);
    edges = crate::input::ActionSnapshot::with_button_state(
        crate::input::Action::Shoot,
        crate::input::ButtonState::Released,
    );
    capture.observe(&edges);
    let fresh = capture.command(11);
    assert_eq!(
        fresh.release.unwrap().token,
        fresh.initiation.unwrap(),
        "dead token cannot capture a fresh release"
    );
    let mut next = command(true, true);
    next.activation = fresh;
    frame.predict_with_liveness(
        &mut ctx.registry.borrow_mut(),
        &mut next,
        PredictedStep {
            tick: 11,
            pawn_network: 77,
            dt_ms: 1000.0 / 60.0,
            owner_alive: false,
            block_during_reload: false,
            hand_lowers: false,
        },
        Some(Default::default()),
        &Default::default(),
        None,
    );
    assert!(
        frame.due.is_empty(),
        "dead owner cannot restart or produce later ordinals"
    );
}

#[test]
fn client_weapon_held_reload_does_not_cancel_later_burst_ordinals() {
    let (mut registry, _, id) = fixture(
        serde_json::json!({"trigger":"press","recoveryMs":50,"steps":[{"kind":"shot"},{"kind":"wait","durationMs":16},{"kind":"shot"}]}),
        false,
    );
    let mut frame = ClientWeaponFrame::default();
    let mut reload = command(false, false);
    reload.reload = true;
    predict(&mut frame, &mut registry, &mut reload, 0);
    let mut start = command(true, true);
    start.reload = true;
    predict(&mut frame, &mut registry, &mut start, 1);
    for tick in 2..5 {
        let mut held = command(false, false);
        held.reload = true;
        predict(&mut frame, &mut registry, &mut held, tick);
    }
    assert_eq!(
        frame.due.len(),
        2,
        "equip-only pass cannot turn a held reload into repeated cancelling edges"
    );
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .shells_fired,
        2
    );
}

// Regression: after a host hitch the host ran a whole burst in its catch-up
// ticks, so its completion reached the client before the client's own last
// burst shot. The client cancelled its burst, predicted fewer shots than the
// host authorized, and restarted inside the host's recovery.
#[test]
fn client_weapon_host_completion_ahead_of_prediction_keeps_the_remaining_burst_shots() {
    use postretro_net::wire::{ActivationOutcome as O, NetworkId, WireActivationToken};
    let (mut registry, _, id) = fixture(
        serde_json::json!({"trigger":"press","recoveryMs":130,"steps":[
            {"kind":"shot"},{"kind":"wait","durationMs":50},
            {"kind":"shot"},{"kind":"wait","durationMs":50},{"kind":"shot"}]}),
        false,
    );
    let mut frame = ClientWeaponFrame::default();
    let mut start = command(true, true);
    predict(&mut frame, &mut registry, &mut start, 1);
    let token = start
        .activation
        .initiation
        .expect("the press names its start");
    let wire = WireActivationToken {
        start_tick: token.start_tick,
        lane: 0,
    };
    for outcome in [
        O::InitiationAccepted {
            token: wire,
            weapon: NetworkId(3),
            host_tick: 0,
        },
        O::Completed {
            token: wire,
            weapon: NetworkId(3),
            recovery_ticks: 8,
        },
    ] {
        let effect = frame.records.outcome(&mut registry, outcome);
        assert!(effect.is_none_or(|effect| !effect.rejected));
    }
    for tick in 2..9 {
        predict(&mut frame, &mut registry, &mut command(false, false), tick);
    }
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(id)
            .unwrap()
            .shells_fired,
        3,
        "the host fired the whole burst, so the client predicts it too"
    );
    assert_eq!(frame.due.len(), 3);
}

#[test]
fn client_weapon_invalid_old_charge_correction_retracts_only_that_activation() {
    use postretro_foundation::{
        ActivationRelease, ActivationStepDescriptor, IrNode, IrValue, NumberOrIr,
    };
    use postretro_net::wire::{ActivationOutcome as O, NetworkId, WireActivationToken};
    let (mut registry, pawn, id) = fixture(
        serde_json::json!({"trigger":"press","recoveryMs":0,"charge":{"minMs":0,"fullMs":100},"steps":[{"kind":"shot"}]}),
        true,
    );
    let mut component = registry
        .get_component::<WeaponComponent>(id)
        .unwrap()
        .clone();
    let ActivationStepDescriptor::Shot { scale } =
        &mut std::sync::Arc::make_mut(&mut component.primary).steps[0]
    else {
        unreachable!()
    };
    scale.damage = NumberOrIr::Ir(IrNode::Add {
        a: Box::new(IrNode::Mul {
            a: Box::new(IrNode::Mul {
                a: Box::new(IrNode::Input {
                    name: "charge".into(),
                    owner: None,
                }),
                b: Box::new(IrNode::Const {
                    value: IrValue::Number(3e38),
                }),
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(2.0),
            }),
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(1.0),
        }),
    });
    component.secondary = Some(std::sync::Arc::new(serde_json::from_value(serde_json::json!({"trigger":"press","recoveryMs":90,"steps":[{"kind":"shot"},{"kind":"wait","durationMs":100},{"kind":"shot"}]})).unwrap()));
    component.activation_programs = postretro_foundation::WeaponActivationPrograms::install(
        &component.primary,
        component.secondary.as_deref(),
    );
    registry.set_component(id, component).unwrap();
    let mut frame = ClientWeaponFrame::default();
    let token_a = ActivationToken {
        start_tick: 10,
        lane: ActivationLane::Primary,
    };
    let mut first = command(true, true);
    first.activation.initiation = Some(token_a);
    first.activation.release = Some(ActivationRelease {
        token: token_a,
        release_tick: 10,
    });
    predict(&mut frame, &mut registry, &mut first, 10);
    let a = frame.due.pop().unwrap();
    assert_eq!(a.shot.activation.charge, 0.0);
    let resolution = weapon::resolve_client_shot(
        Some(pawn),
        a.component,
        &a.pellet_salt,
        0,
        Vec3::ZERO,
        Vec3::NEG_Z,
        &a.placement,
        &crate::collision::moving::CombinedCollisionWorld::static_only(
            &crate::collision::CollisionWorld::new(),
            crate::collision::MovingBody::Nobody,
        ),
        postretro_collision::EnvironmentView::level_only(0.0),
        &registry,
        &crate::scripting_systems::hit_zones::HitZoneStore::new(),
        postretro_entities::LiveFriendlyFire::engine_defaults(),
        0.0,
        a.shot.clone(),
    );
    let mut predicted = weapon::ClientPredictedShots::new();
    predicted.predict(
        a.shot.activation.shot_id,
        id,
        &resolution,
        a.cooldown_before,
        a.cooldown_after,
        a.presentation,
    );
    let flight = sim::spawn_projectile(
        &mut registry,
        pawn,
        id,
        resolution.projectile_launch.unwrap(),
        Some(a.shot.activation.shot_id),
        sim::ProjectileSource {
            weapon: None,
            activation: None,
            attackerless: false,
        },
    )
    .unwrap();
    let mut next = command(false, false);
    next.secondary_button = weapon::FireButtonState {
        pressed: true,
        active: true,
    };
    predict(&mut frame, &mut registry, &mut next, 11);
    let token_b = next.activation.initiation.unwrap();
    let before = registry
        .get_component::<WeaponComponent>(id)
        .unwrap()
        .cooldown_remaining_ms;
    let wire_a = WireActivationToken {
        start_tick: 10,
        lane: 0,
    };
    frame.records.outcome(
        &mut registry,
        O::InitiationAccepted {
            token: wire_a,
            weapon: NetworkId(17),
            host_tick: 0,
        },
    );
    let effect = frame
        .records
        .outcome(
            &mut registry,
            O::ExecutionAccepted {
                token: wire_a,
                weapon: NetworkId(17),
                charge_millionths: 1_000_000,
                recovery_ticks: 0,
            },
        )
        .unwrap();
    assert!(
        effect.terminal && effect.rejected,
        "strict overflow cannot leave incorrect prediction live"
    );
    assert!(
        effect.recovery_ms.is_none(),
        "old correction cannot overwrite B recovery"
    );
    let mut old = a.shot.clone();
    assert!(
        !frame.records.correct_new_shot(&mut old),
        "pending old snapshots also abort"
    );
    predicted.apply_verdict(&mut registry, a.shot.activation.shot_id, false, false);
    assert!(!registry.exists(flight));
    let component = registry.get_component::<WeaponComponent>(id).unwrap();
    assert_eq!(component.state.activation_cursor().unwrap().token, token_b);
    assert_eq!(component.cooldown_remaining_ms, before);
    assert_eq!(frame.due.len(), 1, "new B remains queued");
}

// Own-hitscan impact bursts. The fixture queues three due press-burst shots at
// the camera's aim, so a one-contact scene yields three predicted contacts.
mod impact_burst {
    use super::*;

    const SHOTS: usize = 3;

    /// How many bursts were raised since the last call.
    fn bursts(app: &mut crate::App) -> usize {
        let ctx = app.session.as_ref().unwrap().scripting.script_ctx.clone();
        let mut raised = Vec::new();
        ctx.registry
            .borrow_mut()
            .drain_impact_particle_requests_into(&mut raised);
        raised.len()
    }

    fn wall_ahead(app: &mut crate::App, distance: f32) {
        let (eye, forward) = app.camera.aim_ray();
        let center = eye + forward * distance;
        let side = forward.cross(Vec3::Y).normalize_or_zero();
        let up = Vec3::Y;
        app.collision_world = crate::collision::CollisionWorld::from_triangles_for_test(
            vec![
                center - side * 4.0 - up * 4.0,
                center + side * 4.0 - up * 4.0,
                center + side * 4.0 + up * 4.0,
                center - side * 4.0 + up * 4.0,
            ],
            vec![[0, 1, 2], [0, 2, 3]],
        );
    }

    fn target_ahead(app: &crate::App, distance: f32) {
        let (eye, forward) = app.camera.aim_ray();
        let ctx = app.session.as_ref().unwrap().scripting.script_ctx.clone();
        let mut registry = ctx.registry.borrow_mut();
        let target = registry.spawn(Transform {
            position: eye + forward * distance,
            ..Default::default()
        });
        registry
            .set_component(
                target,
                HealthComponent::from_descriptor(
                    &serde_json::from_value(serde_json::json!({
                        "max":100.0,"hitbox":{"halfExtents":[0.05,0.05,0.05]}
                    }))
                    .unwrap(),
                ),
            )
            .unwrap();
    }

    fn fire_all(app: &mut crate::App) -> Vec<postretro_entities::WeaponEmission> {
        bursts(app);
        let aim = app.presented_aim_pose(0.0);
        let mut emissions = Vec::new();
        app.run_client_fire_path_post_loop(0.0, 0.0, aim, &mut emissions);
        assert_eq!(app.client_fire_resolutions.len(), SHOTS);
        emissions
    }

    fn impacts(emissions: &[postretro_entities::WeaponEmission]) -> usize {
        emissions.iter().filter(|e| e.address == "impact").count()
    }

    #[test]
    fn client_own_hitscan_fire_bursts_once_per_world_contact() {
        let mut app = presented_catchup_app(false);
        wall_ahead(&mut app, 8.0);
        let emissions = fire_all(&mut app);
        assert_eq!(impacts(&emissions), SHOTS);
        assert_eq!(
            bursts(&mut app),
            SHOTS,
            "one burst per predicted world contact"
        );
    }

    #[test]
    fn client_own_hitscan_fire_bursts_once_per_entity_contact() {
        let mut app = presented_catchup_app(false);
        target_ahead(&app, 5.0);
        let emissions = fire_all(&mut app);
        assert_eq!(impacts(&emissions), SHOTS);
        assert_eq!(
            bursts(&mut app),
            SHOTS,
            "one burst per predicted entity contact"
        );
    }

    #[test]
    fn client_own_hitscan_burst_count_equals_the_impact_emission_contact_count() {
        // Whatever the scene resolves, the bursts are exactly the contacts the
        // `impact` emission carries, so the sound and the sparks stay one-to-one.
        let mut app = presented_catchup_app(false);
        target_ahead(&app, 5.0);
        wall_ahead(&mut app, 8.0);
        let emissions = fire_all(&mut app);
        let contacts: usize = emissions
            .iter()
            .filter(|e| e.address == "impact")
            .map(|e| match &e.emitter {
                postretro_entities::Emitter::Contacts(contacts) => contacts.len(),
                _ => 0,
            })
            .sum();
        assert!(contacts >= SHOTS);
        assert_eq!(bursts(&mut app), contacts);
    }

    fn observed_impact(points: &[Vec3]) -> crate::netcode::weapon_cues::ObserverWeaponCueDelivery {
        crate::netcode::weapon_cues::ObserverWeaponCueDelivery {
            shot_id: postretro_foundation::ShotId::from_parts(
                9,
                40,
                postretro_foundation::ActivationLane::Primary,
                0,
            ),
            kind: crate::netcode::weapon_cues::WeaponCueKind::Impact,
            tick: 0,
            sound: None,
            additional_sound: None,
            alias: None,
            emitter: postretro_entities::Emitter::Contacts(
                points
                    .iter()
                    .map(|&point| postretro_entities::ImpactContact::new(point, Vec3::Y, None))
                    .collect(),
            ),
            weapon: None,
            damage_type: None,
        }
    }

    // The frame's observer step bursts a received cue once per contact, only
    // in the frame it arrived: the next frame's net poll rebuilds the list
    // before the step runs again.
    #[test]
    fn client_frame_bursts_observed_impact_cues_once_in_their_arrival_frame() {
        let mut app = presented_catchup_app(false);
        let registry = app
            .session
            .as_ref()
            .unwrap()
            .scripting
            .script_ctx
            .registry
            .clone();
        app.observer_weapon_cues = vec![observed_impact(&[Vec3::ZERO, Vec3::X])];

        app.spawn_observer_impact_bursts(&mut registry.borrow_mut(), 1.0 / 60.0);
        assert_eq!(bursts(&mut app), 2);

        app.net_poll_and_apply(1.0 / 60.0);
        assert!(app.observer_weapon_cues.is_empty());
        app.spawn_observer_impact_bursts(&mut registry.borrow_mut(), 1.0 / 60.0);
        assert_eq!(
            bursts(&mut app),
            0,
            "a cue never bursts again in a later frame"
        );
    }

    // A frame without a client endpoint already burst from its own simulation,
    // so the observer step adds nothing even if a cue were present.
    #[test]
    fn single_player_and_host_frames_take_no_observer_burst_route() {
        let mut solo = crate::startup::lifecycle::tests::test_app();
        let mut host = crate::startup::lifecycle::tests::test_app();
        host.session.as_mut().unwrap().net_endpoint = crate::netcode::NetEndpoint::from_role(
            &crate::netcode::NetRole::Host { port: 0 },
            None,
        )
        .unwrap();
        for app in [&mut solo, &mut host] {
            app.observer_weapon_cues = vec![observed_impact(&[Vec3::ZERO])];
            let registry = app
                .session
                .as_ref()
                .unwrap()
                .scripting
                .script_ctx
                .registry
                .clone();
            app.spawn_observer_impact_bursts(&mut registry.borrow_mut(), 1.0 / 60.0);
            assert_eq!(bursts(app), 0);
        }
    }

    #[test]
    fn client_dry_and_silent_pulls_spawn_no_burst() {
        for presentation in [
            weapon::ClientPullPresentation::DryFire,
            weapon::ClientPullPresentation::Silent,
        ] {
            let mut app = presented_catchup_app(false);
            wall_ahead(&mut app, 8.0);
            target_ahead(&app, 5.0);
            for queued in &mut app.client_weapon.due {
                queued.presentation = presentation;
            }
            let emissions = fire_all(&mut app);
            assert_eq!(impacts(&emissions), 0, "{presentation:?} raises no impact");
            assert_eq!(bursts(&mut app), 0, "{presentation:?} spawns no burst");
        }
    }
}

// --- Third-person weapon mount routing ---------------------------------------

// A connected client's own pawn mounts only from the replicated active weapon,
// so a committed repoint re-mounts single player's pawn but leaves the client's
// mount for the snapshot apply. See: context/lib/networking.md §Weapon placement
// is content
#[test]
fn a_repoint_remounts_a_single_player_pawn_and_leaves_a_client_own_pawn_mount_alone() {
    use postretro_entities::EntityTypeDescriptor;
    use postretro_entities::components::mesh::MeshComponent;
    use postretro_entities::data_descriptors::MeshDescriptor;

    const GRIP: &str = "models/grip_tape.gltf";
    let player = EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some("player".to_string()),
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: None,
        weapon_speed: None,
        touchable: None,
        mesh: Some(MeshDescriptor {
            model: "models/rig.gltf".to_string(),
            shadow_only: false,
            attachments: [("hand_r".to_string(), GRIP.to_string())]
                .into_iter()
                .collect(),
            shadow_bias_scale: 1.0,
            animations: Default::default(),
            default_state: None,
            locomotion: None,
            mounts: None,
            glow: None,
        }),
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    };
    for client in [false, true] {
        let (mut registry, pawn, _) = fixture(single_shot(), false);
        registry
            .set_component(
                pawn,
                MeshComponent::stateless("models/rig.gltf".to_string()),
            )
            .unwrap();
        let mut app = crate::startup::lifecycle::tests::test_app();
        let session = app.session.as_mut().unwrap();
        let ctx = session.scripting.script_ctx.clone();
        *ctx.registry.borrow_mut() = registry;
        ctx.data_registry.borrow_mut().entities = vec![player.clone()];
        if client {
            session.net_endpoint = crate::netcode::NetEndpoint::from_role(
                &crate::netcode::NetRole::Connect {
                    addr: std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 1)),
                },
                None,
            )
            .unwrap();
        }

        app.update_repointed_weapon_attachments(&ctx, &[pawn]);

        let registry = ctx.registry.borrow();
        let mounted: Vec<(&str, &str)> = registry
            .get_component::<MeshComponent>(pawn)
            .unwrap()
            .attachments
            .iter()
            .map(|attachment| (attachment.socket.as_str(), attachment.model.as_str()))
            .collect();
        let expected = if client {
            vec![]
        } else {
            vec![("hand_r", GRIP)]
        };
        assert_eq!(mounted, expected, "client endpoint: {client}");
    }
}

// --- Vault fire gate ---------------------------------------------------------

/// Put the fixture pawn mid-vault (`elapsed_ms` into a 320 ms vault) with fire
/// allowed or not, or back to `Normal` with `None`.
fn set_vault(registry: &mut EntityRegistry, pawn: EntityId, vault: Option<(f32, bool)>) {
    let mut movement = registry
        .get_component::<PlayerMovementComponent>(pawn)
        .unwrap()
        .clone();
    match vault {
        Some((elapsed_ms, allow_fire)) => {
            movement.vault = Some(postretro_foundation::VaultParams {
                max_height: 1.6,
                swim_max_height: 0.9,
                duration_ms: 320.0,
                from: postretro_foundation::VaultEntry::default(),
                allow_fire,
            });
            movement.movement_state = postretro_foundation::MovementState::Vault {
                elapsed_ms,
                target: Vec3::new(1.0, 1.0, 0.0),
                start_offset: Vec3::new(-0.8, -0.7, 0.0),
                mover: None,
                entry_speed: 0.0,
            };
        }
        None => movement.movement_state = postretro_foundation::MovementState::Normal,
    }
    registry.set_component(pawn, movement).unwrap();
}

fn single_shot() -> serde_json::Value {
    serde_json::json!({"trigger":"press","recoveryMs":16.0,"steps":[{"kind":"shot"}]})
}

#[test]
fn client_weapon_vault_refuses_starts_until_its_last_tick_unless_fire_is_allowed() {
    for (vault, starts) in [
        (Some((16.0, false)), false),
        (Some((320.0, false)), true),
        (Some((16.0, true)), true),
    ] {
        let (mut registry, pawn, _) = fixture(single_shot(), false);
        set_vault(&mut registry, pawn, vault);
        let mut frame = ClientWeaponFrame::default();
        let mut command = command(true, true);
        predict(&mut frame, &mut registry, &mut command, 0);
        assert_eq!(
            command.activation.initiation.is_some(),
            starts,
            "{vault:?}: a start is sent only when the gate is open"
        );
        assert_eq!(frame.due.len(), usize::from(starts), "{vault:?}");
    }
}

#[test]
fn client_weapon_vault_entry_stops_a_burst_and_a_held_trigger_fires_after_exit() {
    let burst = serde_json::json!({"trigger":"press","recoveryMs":16.0,"steps":[{"kind":"shot"},{"kind":"wait","durationMs":32.0},{"kind":"shot"},{"kind":"wait","durationMs":32.0},{"kind":"shot"}]});
    let (mut registry, pawn, _) = fixture(burst, false);
    let mut frame = ClientWeaponFrame::default();
    let mut start = command(true, true);
    predict(&mut frame, &mut registry, &mut start, 0);
    assert_eq!(frame.due.len(), 1, "the burst's first shot");
    // The vault starts; the burst's later shots never fire.
    set_vault(&mut registry, pawn, Some((16.0, false)));
    for tick in 1..8 {
        let mut held = command(false, false);
        predict(&mut frame, &mut registry, &mut held, tick);
    }
    assert_eq!(frame.due.len(), 1, "vault entry stops the burst");

    // A press made mid-vault and held to exit fires on the exit, without a
    // re-press, for a press trigger and a hold trigger alike.
    for action in [
        single_shot(),
        serde_json::json!({"trigger":"hold","recoveryMs":16.0,"steps":[{"kind":"shot"}]}),
    ] {
        let (mut registry, pawn, _) = fixture(action.clone(), false);
        let mut frame = ClientWeaponFrame::default();
        set_vault(&mut registry, pawn, Some((16.0, false)));
        let mut press = command(true, true);
        predict(&mut frame, &mut registry, &mut press, 0);
        for tick in 1..4 {
            let mut held = command(false, true);
            predict(&mut frame, &mut registry, &mut held, tick);
            assert!(
                held.activation.initiation.is_none(),
                "{action}: still vaulting"
            );
        }
        set_vault(&mut registry, pawn, None);
        let mut held = command(false, true);
        predict(&mut frame, &mut registry, &mut held, 4);
        assert!(
            held.activation.initiation.is_some(),
            "{action}: the held trigger fires on exit"
        );
    }
}

/// A press charge of `shots` shots, 32 ms apart, whose charge `vault` either
/// interrupts (`None` leaves `interruptedBy` out) or does not.
fn vault_charge(vault: Option<bool>, shots: usize) -> serde_json::Value {
    let mut steps = vec![serde_json::json!({"kind":"shot"})];
    for _ in 1..shots {
        steps.push(serde_json::json!({"kind":"wait","durationMs":32.0}));
        steps.push(serde_json::json!({"kind":"shot"}));
    }
    let mut charge = serde_json::json!({"minMs":0,"fullMs":100});
    if let Some(vault) = vault {
        charge["interruptedBy"] = serde_json::json!({ "vault": vault });
    }
    serde_json::json!({"trigger":"press","recoveryMs":16.0,"charge":charge,"steps":steps})
}

fn charging(registry: &EntityRegistry, weapon: EntityId) -> bool {
    matches!(
        registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .state,
        postretro_entities::components::wieldable_state::WieldableState::Charging(_)
    )
}

fn released(token: ActivationToken, tick: u32) -> sim::SimCommand {
    let mut command = command(false, false);
    command.activation.release = Some(postretro_foundation::ActivationRelease {
        token,
        release_tick: tick,
    });
    command
}

// A charge whose action opts out of vault interruption keeps charging through
// the vault. A release made mid-vault is held, not sent, and released on the
// first tick after the vault, where the charged shot fires; pressing the
// trigger again before the exit keeps it charging. With the default, or
// `vault: true`, vault entry cancels the charge as before.
#[test]
fn client_weapon_a_charge_the_vault_spares_fires_its_mid_vault_release_after_exit() {
    for slot in [0, WIELDABLE_SLOT_CAPACITY - 1] {
        spared_charge_fires_its_mid_vault_release(slot);
    }

    // Pressed again before the exit: still charging after it, until released.
    let (mut registry, pawn, id) = fixture(vault_charge(Some(false), 1), false);
    let mut frame = ClientWeaponFrame::default();
    let mut start = command(true, true);
    predict(&mut frame, &mut registry, &mut start, 0);
    let token = start.activation.initiation.unwrap();
    set_vault(&mut registry, pawn, Some((16.0, false)));
    predict(&mut frame, &mut registry, &mut released(token, 1), 1);
    predict(&mut frame, &mut registry, &mut command(true, true), 2);
    set_vault(&mut registry, pawn, None);
    let mut held = command(false, true);
    predict(&mut frame, &mut registry, &mut held, 3);
    assert!(held.activation.release.is_none(), "re-pressed: no release");
    assert!(frame.due.is_empty() && charging(&registry, id));
    predict(&mut frame, &mut registry, &mut released(token, 4), 4);
    assert_eq!(frame.due.len(), 1, "the later release fires the charge");

    for interrupts in [None, Some(true)] {
        let (mut registry, pawn, id) = fixture(vault_charge(interrupts, 1), false);
        let mut frame = ClientWeaponFrame::default();
        let mut start = command(true, true);
        predict(&mut frame, &mut registry, &mut start, 0);
        let token = start.activation.initiation.unwrap();
        set_vault(&mut registry, pawn, Some((16.0, false)));
        predict(&mut frame, &mut registry, &mut command(false, true), 1);
        assert!(!charging(&registry, id), "{interrupts:?}: entry cancels");
        predict(&mut frame, &mut registry, &mut released(token, 2), 2);
        set_vault(&mut registry, pawn, None);
        predict(&mut frame, &mut registry, &mut command(false, false), 3);
        assert!(frame.due.is_empty(), "{interrupts:?}: nothing fires");
    }
}

fn spared_charge_fires_its_mid_vault_release(slot: usize) {
    let (mut registry, pawn, id) = fixture(vault_charge(Some(false), 1), false);
    let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
    inventory.wieldables.swap(0, slot);
    inventory.active_slot = slot;
    registry.set_component(pawn, inventory).unwrap();
    let mut frame = ClientWeaponFrame::default();
    let mut start = command(true, true);
    predict(&mut frame, &mut registry, &mut start, 0);
    let token = start.activation.initiation.unwrap();
    set_vault(&mut registry, pawn, Some((16.0, false)));
    predict(&mut frame, &mut registry, &mut command(false, true), 1);
    assert!(charging(&registry, id), "vault entry spares the charge");
    let mut release = released(token, 2);
    predict(&mut frame, &mut registry, &mut release, 2);
    assert!(
        release.activation.release.is_none(),
        "a mid-vault release is held, not sent"
    );
    predict(&mut frame, &mut registry, &mut command(false, false), 3);
    assert!(frame.due.is_empty() && charging(&registry, id));
    set_vault(&mut registry, pawn, None);
    let mut exit = command(false, false);
    predict(&mut frame, &mut registry, &mut exit, 4);
    assert_eq!(
        exit.activation.release,
        Some(postretro_foundation::ActivationRelease {
            token,
            release_tick: 4,
        }),
        "the held release is sent stamped on the first tick after the vault"
    );
    assert_eq!(frame.due.len(), 1, "the charged shot fires on exit");
    assert!((frame.due[0].shot.activation.charge - 4.0 / 6.0).abs() < 1e-6);
}

// The opt-out covers the charge phase only: once a spared charge's shot fires
// before the vault, entry stops the rest of its burst. Death cancels a spared
// charge mid-vault, as it cancels any execution.
#[test]
fn client_weapon_a_spared_charge_stops_its_burst_once_fired_and_dies_with_its_owner() {
    let (mut registry, pawn, _) = fixture(vault_charge(Some(false), 3), false);
    let mut frame = ClientWeaponFrame::default();
    let mut start = command(true, true);
    predict(&mut frame, &mut registry, &mut start, 0);
    let token = start.activation.initiation.unwrap();
    predict(&mut frame, &mut registry, &mut released(token, 1), 1);
    assert_eq!(frame.due.len(), 1, "the burst's first shot");
    set_vault(&mut registry, pawn, Some((16.0, false)));
    for tick in 2..10 {
        predict(&mut frame, &mut registry, &mut command(false, false), tick);
    }
    assert_eq!(frame.due.len(), 1, "vault entry stops the fired burst");

    let (mut registry, pawn, id) = fixture(vault_charge(Some(false), 1), false);
    let mut frame = ClientWeaponFrame::default();
    predict(&mut frame, &mut registry, &mut command(true, true), 0);
    set_vault(&mut registry, pawn, Some((16.0, false)));
    predict(&mut frame, &mut registry, &mut command(false, true), 1);
    assert!(charging(&registry, id));
    let mut health = registry
        .get_component::<HealthComponent>(pawn)
        .unwrap()
        .clone();
    health.current = 0.0;
    registry.set_component(pawn, health).unwrap();
    predict(&mut frame, &mut registry, &mut command(false, true), 2);
    assert!(!charging(&registry, id), "death cancels the spared charge");
    set_vault(&mut registry, pawn, None);
    predict(&mut frame, &mut registry, &mut command(false, false), 3);
    assert!(frame.due.is_empty());
}

/// A connected client holding a one-shot projectile weapon, its pawn drifting +X
/// toward a classic teleporter that sends it to (20, 0, 0) a quarter turn to the left.
fn teleporting_shooter() -> crate::App {
    use crate::runtime_teleporters::app_tests::{classic, client_app, level, region};
    let action = serde_json::json!({"trigger":"press","recoveryMs":50.0,"steps":[{"kind":"shot"}]});
    let (mut registry, pawn, weapon_id) = fixture(action, true);
    if let Ok(postretro_entities::ComponentValue::Weapon(component)) =
        registry.get_component_value_mut(weapon_id, postretro_entities::ComponentKind::Weapon)
    {
        // Isolates the aim choice from bloom dispersion.
        component.bloom_per_shot_degrees = 0.0;
        component.bloom_max_degrees = 0.0;
    }
    let start = Vec3::new(-1.15, 0.0, 0.0);
    registry
        .set_component(
            pawn,
            Transform {
                position: start,
                ..Default::default()
            },
        )
        .unwrap();
    let mut movement = registry
        .get_component::<PlayerMovementComponent>(pawn)
        .unwrap()
        .clone();
    movement.velocity = Vec3::X * 6.0;
    let eye_height = movement.capsule.eye_height;
    registry.set_component(pawn, movement).unwrap();
    registry.mark_local_player_pawn(pawn).unwrap();
    let facing = crate::build_sim_command(
        &crate::input::ActionSnapshot::neutral(),
        &crate::camera::Camera::new(Vec3::ZERO, 0.0, 0.0),
        crate::sim_intents::SimIntents::default(),
    )
    .movement
    .facing_yaw;
    let level = level(vec![classic(
        1,
        region(Vec3::new(-1.0, -50.0, -5.0), Vec3::new(1.0, 50.0, 5.0)),
        Vec3::new(20.0, 0.0, 0.0),
        facing + std::f32::consts::FRAC_PI_2,
    )]);
    let mut app = client_app(&level, registry);
    app.camera = crate::camera::Camera::new(start + Vec3::Y * eye_height, 0.0, 0.2);
    app.frame_timing = crate::frame_timing::FrameTiming::new(
        crate::frame_timing::InterpolableState::new(app.camera.position),
    );
    app
}

/// One predicted tick through the frame loop's seam: the weapon predicts on this
/// tick's command (pressing fire when `fire`), then movement. Yields the eye and
/// view the camera settled on, and whether the pawn teleported.
fn shooter_tick(app: &mut crate::App, tick: u32, fire: bool) -> (Vec3, Vec3, bool) {
    let result = app.run_client_predicted_tick(true, |app| {
        let mut command = crate::build_sim_command(
            &crate::input::ActionSnapshot::neutral(),
            &app.camera,
            crate::sim_intents::SimIntents::default(),
        );
        command.fire_button = weapon::FireButtonState {
            pressed: fire,
            active: fire,
        };
        let ctx = app.session.as_ref().unwrap().scripting.script_ctx.clone();
        predict(
            &mut app.client_weapon,
            &mut ctx.registry.borrow_mut(),
            &mut command,
            tick,
        );
        crate::runtime_teleporters::app_tests::predicted_step(app, command.movement, tick)
    });
    let (eye, view) = app.camera.aim_ray();
    (
        eye,
        view,
        result.is_some_and(|result| result.movement_events.teleport.is_some()),
    )
}

fn resolved_launch(app: &mut crate::App) -> (Vec3, Vec3) {
    let aim = app.presented_aim_pose(0.5);
    let mut emissions = Vec::new();
    app.run_client_fire_path_post_loop(0.0, 0.0, aim, &mut emissions);
    let [resolution] = app.client_fire_resolutions.as_slice() else {
        panic!("one predicted shot resolves");
    };
    let launch = resolution.projectile_launch.as_ref().unwrap();
    (launch.origin, launch.direction)
}

// The host fires each shot after that tick's movement, so a shot a predicting
// client fires on the tick before a teleport later in the same frame leaves that
// tick's eye along that tick's view, not the frame's presented arrival; a shot on
// the teleport tick itself leaves the arrival eye along the rotated view.
#[test]
fn teleport_client_shot_keeps_its_firing_tick_aim_across_a_later_catchup_teleport() {
    let mut app = teleporting_shooter();
    let (eye, view, teleported) = shooter_tick(&mut app, 10, true);
    assert!(!teleported, "fixture: the shot's tick stays at the source");
    let (arrival_eye, arrival_view, teleported) = shooter_tick(&mut app, 11, false);
    assert!(teleported, "fixture: the next catch-up tick teleports");
    assert!(arrival_eye.distance(eye) > 10.0 && arrival_view.distance(view) > 0.5);
    let (origin, direction) = resolved_launch(&mut app);
    assert!(
        origin.distance(eye) < 1.0e-5,
        "the shot left {origin}, not its tick's eye {eye}"
    );
    assert!(direction.distance(view) < 1.0e-5);

    let mut app = teleporting_shooter();
    let _ = shooter_tick(&mut app, 10, false);
    let (arrival_eye, arrival_view, teleported) = shooter_tick(&mut app, 11, true);
    assert!(teleported, "fixture: the shot's own tick teleports");
    let (origin, direction) = resolved_launch(&mut app);
    assert!(
        origin.distance(arrival_eye) < 1.0e-5,
        "leaves the arrival eye"
    );
    assert!(
        direction.distance(arrival_view) < 1.0e-5,
        "along the rotated view"
    );
    assert!((app.camera.yaw - std::f32::consts::FRAC_PI_2).abs() < 1.0e-5);
}

mod switch_settlement {
    use super::*;
    use crate::client_weapon::{ActiveSlotResyncObservation, settle_switch_resolution};
    use crate::input::{
        Action, ActionSnapshot, ButtonState, GameplayInputLatch, WieldableSelectionPolicy,
    };
    use crate::netcode::CurrentSwitchResolution;
    use postretro_entities::components::wieldable_state::WieldableState;

    const OCCUPIED: [bool; 2] = [true, true];

    /// A movement pawn holding slot 0, with a second weapon in slot 1.
    fn two_slot_pawn() -> (EntityRegistry, EntityId, [EntityId; 2]) {
        let (mut registry, pawn, first) = fixture(
            serde_json::json!({"trigger":"press","recoveryMs":50.0,"steps":[{"kind":"shot"}]}),
            false,
        );
        let component = registry
            .get_component::<WeaponComponent>(first)
            .unwrap()
            .clone();
        let second = registry.spawn(Transform::default());
        registry.set_component(second, component).unwrap();
        let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        inventory.wieldables[1] = Some(second);
        registry.set_component(pawn, inventory).unwrap();
        (registry, pawn, [first, second])
    }

    fn edit_inventory(
        registry: &mut EntityRegistry,
        pawn: EntityId,
        edit: impl FnOnce(&mut Inventory),
    ) {
        let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        edit(&mut inventory);
        registry.set_component(pawn, inventory).unwrap();
    }

    fn set_state(registry: &mut EntityRegistry, weapon: EntityId, state: WieldableState) {
        let mut component = registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone();
        component.state = state;
        registry.set_component(weapon, component).unwrap();
    }

    /// A selection that has queued a direct-select commit by `select` while
    /// `active` is held.
    fn latch_committing(select: Action, active: usize) -> GameplayInputLatch {
        let mut latch = GameplayInputLatch::default();
        latch.wieldable_selection_mut().advance_frame(
            &ActionSnapshot::with_button_state(select, ButtonState::Pressed),
            &OCCUPIED,
            Some(active),
            WieldableSelectionPolicy {
                commit_on_direct_select: true,
                cycle_dwell_ms: 0.0,
            },
            0.0,
        );
        latch
    }

    // Regression: a host refusal of the active-slot re-sync (the slot the
    // player already holds) rolled back to that same slot and then reset the
    // selection, wiping a weapon choice the player was making meanwhile.
    #[test]
    fn same_slot_resync_refusal_keeps_the_in_progress_selection() {
        let (mut registry, pawn, _) = two_slot_pawn();
        // An earlier accepted switch left its origin behind.
        edit_inventory(&mut registry, pawn, |inventory| {
            inventory.switch_origin = Some(1);
        });
        let mut latch = latch_committing(Action::SelectWieldable2, 0);
        assert_eq!(latch.wieldable_selection().cursor_slot(), Some(1));

        settle_switch_resolution(
            &mut registry,
            &mut latch,
            CurrentSwitchResolution::Refused {
                target_slot: 0,
                rollback_slot: 0,
                last_weapon_slot: Some(1),
            },
        );

        assert_eq!(
            registry
                .get_component::<Inventory>(pawn)
                .unwrap()
                .active_slot,
            0
        );
        assert_eq!(latch.wieldable_selection().cursor_slot(), Some(1));
        assert_eq!(
            latch
                .wieldable_selection_mut()
                .take_pending_commit(&OCCUPIED, Some(0)),
            Some(1),
            "the queued choice survives"
        );
    }

    #[test]
    fn refusal_that_rolls_back_resets_the_selection_to_the_restored_slot() {
        let (mut registry, pawn, _) = two_slot_pawn();
        // Switched 0 -> 1 locally; the lower has already repointed.
        edit_inventory(&mut registry, pawn, |inventory| {
            inventory.active_slot = 1;
            inventory.switch_origin = Some(0);
        });
        let mut latch = latch_committing(Action::SelectWieldable1, 1);

        settle_switch_resolution(
            &mut registry,
            &mut latch,
            CurrentSwitchResolution::Refused {
                target_slot: 1,
                rollback_slot: 0,
                last_weapon_slot: None,
            },
        );

        assert_eq!(
            registry
                .get_component::<Inventory>(pawn)
                .unwrap()
                .active_slot,
            0
        );
        assert_eq!(latch.wieldable_selection().cursor_slot(), Some(0));
        assert_eq!(
            latch
                .wieldable_selection_mut()
                .take_pending_commit(&OCCUPIED, Some(0)),
            None
        );
    }

    // A same-slot refusal is not always the re-sync: a refused round trip
    // (0 -> 1 -> 0) rebases to the slot it returns to. When it cancels a raise
    // still running locally, the player saw a change, so the selection resets.
    #[test]
    fn same_slot_refusal_that_cancels_a_raise_resets_the_selection() {
        let (mut registry, pawn, [first, _]) = two_slot_pawn();
        edit_inventory(&mut registry, pawn, |inventory| {
            inventory.switch_origin = Some(1);
        });
        set_state(&mut registry, first, WieldableState::Raising);
        let mut latch = latch_committing(Action::SelectWieldable2, 0);

        settle_switch_resolution(
            &mut registry,
            &mut latch,
            CurrentSwitchResolution::Refused {
                target_slot: 0,
                rollback_slot: 0,
                last_weapon_slot: Some(1),
            },
        );

        assert_eq!(
            registry
                .get_component::<WeaponComponent>(first)
                .unwrap()
                .state,
            WieldableState::Idle
        );
        assert_eq!(latch.wieldable_selection().cursor_slot(), Some(0));
        assert_eq!(
            latch
                .wieldable_selection_mut()
                .take_pending_commit(&OCCUPIED, Some(0)),
            None
        );
    }

    // Regression: the observation treated a retained `switch_origin` as a
    // switch in flight, so after the first accepted switch the re-sync never
    // armed again.
    #[test]
    fn resync_observation_ignores_a_retained_switch_origin() {
        let (mut registry, pawn, [_, second]) = two_slot_pawn();
        edit_inventory(&mut registry, pawn, |inventory| {
            inventory.active_slot = 1;
            inventory.switch_origin = Some(0);
        });
        let read = |registry: &EntityRegistry| {
            ActiveSlotResyncObservation::read(registry, pawn, false, Some(0))
                .expect("the pawn holds a weapon")
        };
        let settled = read(&registry);
        assert!(
            !settled.local_switching,
            "a settled switch is not in flight"
        );
        assert_eq!(settled.local_active_slot, 1);

        set_state(&mut registry, second, WieldableState::Raising);
        assert!(read(&registry).local_switching, "raising");
        set_state(&mut registry, second, WieldableState::Idle);
        edit_inventory(&mut registry, pawn, |inventory| {
            inventory.switch_target = Some(0);
        });
        assert!(read(&registry).local_switching, "a switch target");
    }
}
