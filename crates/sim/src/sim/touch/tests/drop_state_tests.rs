use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::weapon::{ReloadFeedback, WeaponComponent};
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{
    AmmoReserve, ComponentKind, DeferredEffectComponent, EntityRegistry, TouchMode, Transform,
};
use postretro_foundation::PlayerMovementComponent;

use super::*;
use crate::collision::SKIN_DISTANCE;

#[test]
fn drop_cancels_charge_and_future_shots_without_refunding_resources_or_recovery() {
    use postretro_entities::components::projectile::ProjectileComponent;
    use postretro_entities::components::weapon_resource::{WeaponCell, WeaponHeat};
    use postretro_foundation::{
        ActivationCursor, ActivationLane, ActivationPhase, ActivationToken, CellResource,
        HeatResource,
    };

    for charging in [true, false] {
        for resource in 0..4 {
            let mut registry = EntityRegistry::new();
            let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
            let item = spawn_item(
                &mut registry,
                "ion",
                Vec3::new(10.0, 2.0, 0.0),
                TouchMode::Auto,
                7,
            );
            held_item(&mut registry, pawn, item);
            let mut weapon = registry
                .get_component::<WeaponComponent>(item)
                .unwrap()
                .clone();
            if resource != 1 {
                weapon.ammo = None;
            }
            if resource == 2 {
                let mut heat = WeaponHeat::fresh(HeatResource {
                    heat_per_shot: 10.0,
                    overheat_at: 100.0,
                    cool_per_second: 5.0,
                    cool_delay_ms: 200.0,
                    overheat_behavior: Default::default(),
                });
                heat.heat = 40.0;
                heat.idle_ms = 20.0;
                weapon.heat = Some(heat);
            }
            if resource == 3 {
                weapon.cell = Some(WeaponCell {
                    tuning: CellResource {
                        capacity: 100.0,
                        cost_per_shot: 10.0,
                        regen_per_second: 5.0,
                        regen_delay_ms: 200.0,
                    },
                    charge: 35.0,
                    idle_ms: 20.0,
                });
            }
            let cursor = ActivationCursor {
                token: ActivationToken {
                    start_tick: 12,
                    lane: ActivationLane::Secondary,
                },
                pawn: 1,
                accepted_tick: 12,
                last_real_tick: 13,
                last_advanced_tick: Some(13),
                phase: if charging {
                    ActivationPhase::Charging
                } else {
                    ActivationPhase::Executing
                },
                step: 2,
                ordinal: 1,
                due_tick: 20,
                charge: 0.5,
                mode: None,
                strike: None,
            };
            weapon.state = if charging {
                WieldableState::Charging(cursor)
            } else {
                WieldableState::Executing(cursor)
            };
            weapon.cooldown_remaining_ms = 87.0;
            weapon.secondary_press_consumed = true;
            let before = weapon.clone();
            registry.set_component(item, weapon).unwrap();
            let projectile = registry.spawn(Transform::default());
            let snapshot: ProjectileComponent = serde_json::from_value(serde_json::json!({
                "direction": [0.0, 0.0, -1.0], "speed": 30.0, "radius": 0.2,
                "remaining_range": 45.0, "remaining_lifetime": 2.0, "damage": 100.0,
                "credit_source": "ion", "owner_pawn": pawn, "owner_weapon": item,
                "spawned": false, "source_weapon": "ion",
            }))
            .unwrap();
            registry
                .set_component(projectile, snapshot.clone())
                .unwrap();

            let events = tick_with_edges(
                &mut TouchSystem::default(),
                &mut registry,
                &floor_world(),
                &[drop_descriptor("ion", TouchMode::Auto, 1.0)],
                &players(&[(PlayerId::Local(pawn), pawn)]),
                &[],
                &[(PlayerId::Local(pawn), true)],
            );

            assert_eq!(events.repointed_pawns, vec![pawn]);
            let dropped = registry.get_component::<WeaponComponent>(item).unwrap();
            assert_eq!(dropped.state, WieldableState::Idle);
            assert_eq!(dropped.cooldown_remaining_ms, before.cooldown_remaining_ms);
            assert_eq!(dropped.magazine, before.magazine);
            assert_eq!(dropped.heat, before.heat);
            assert_eq!(dropped.cell, before.cell);
            assert!(!dropped.secondary_press_consumed);
            assert_eq!(
                registry
                    .get_component::<ProjectileComponent>(projectile)
                    .unwrap(),
                &snapshot
            );
        }
    }
}

#[test]
fn drop_resets_live_weapon_state_preserves_reserve_and_seeds_auto_occupancy() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    let standing_player = spawn_player(&mut registry, Vec3::new(0.0, 2.0, -0.4));
    let item = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 2.0, 0.0),
        TouchMode::Auto,
        3,
    );
    held_item(&mut registry, pawn, item);
    let mut reserve = AmmoReserve::default();
    reserve.credit("cells", 11);
    registry.set_component(pawn, reserve).unwrap();
    let mut weapon = registry
        .get_component::<WeaponComponent>(item)
        .unwrap()
        .clone();
    weapon.state = WieldableState::Reloading;
    weapon.state_remaining_ms = 800;
    weapon.state_total_ms = 1000;
    weapon.state_elapsed_sub_ms = 0.5;
    weapon.reload_credited = 2;
    weapon.cooldown_remaining_ms = 90.0;
    weapon.shoot_press_consumed = true;
    weapon.reload_press_consumed = true;
    weapon.primary_press_held_over_gate = true;
    weapon.secondary_press_held_over_gate = true;
    weapon.mode_switch_hold_until = Some(500);
    weapon.primary_held_past_selection = true;
    weapon.secondary_held_past_selection = true;
    let feedback_tick = weapon.begin_reload_feedback_tick();
    weapon.publish_reload_feedback(ReloadFeedback::Started, feedback_tick);
    registry.set_component(item, weapon).unwrap();
    let deferred = registry.deferred_effect_mut(item).unwrap();
    deferred.pending.push(postretro_entities::PendingEffect {
        kind: postretro_entities::DeferredEffectKind::SetHealth(1.0),
        remaining_us: 100,
    });
    let descriptors = [drop_descriptor("ion", TouchMode::Auto, 1.0)];
    let players = players(&[
        (PlayerId::Local(pawn), pawn),
        (PlayerId::Remote(7), standing_player),
    ]);
    let mut system = TouchSystem::default();

    let events = tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );

    assert_eq!(events.repointed_pawns, vec![pawn]);
    assert_eq!(events.dropped_item_meshes, vec![item]);
    assert!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables
            .iter()
            .all(Option::is_none),
        "release_wieldable repairs the inventory immediately"
    );
    assert_eq!(
        registry
            .get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("cells"),
        11,
        "dropping must not alter the pawn's ammo-reserve balance"
    );
    assert!(
        registry
            .has_component_kind(item, ComponentKind::Touchable)
            .unwrap()
    );
    assert_eq!(
        registry.get_component::<MeshComponent>(item).unwrap().model,
        "dropped-item.glb"
    );
    assert!(
        registry
            .get_component::<Transform>(item)
            .unwrap()
            .position
            .distance(Vec3::new(0.0, 1.0 + SKIN_DISTANCE, -1.0))
            < 1.0e-5,
        "drop rests on the walkable floor one metre ahead of the player"
    );
    let weapon = registry.get_component::<WeaponComponent>(item).unwrap();
    assert_eq!(weapon.magazine, 3, "drop preserves the live magazine");
    assert_eq!(weapon.state, WieldableState::Idle);
    assert_eq!(weapon.state_remaining_ms, 0);
    assert_eq!(weapon.state_total_ms, 0);
    assert!(
        weapon.state_elapsed_sub_ms.abs() < 1.0e-6,
        "drop resets fractional weapon-state progress"
    );
    assert_eq!(weapon.reload_credited, 0);
    assert_eq!(
        weapon.cooldown_remaining_ms, 90.0,
        "drop preserves recovery already owed by the live instance"
    );
    assert!(!weapon.shoot_press_consumed);
    assert!(!weapon.reload_press_consumed);
    assert!(!weapon.primary_press_held_over_gate);
    assert!(!weapon.secondary_press_held_over_gate);
    // A mode switch hold and a selector latch end with the holder (O18).
    assert_eq!(weapon.mode_switch_hold_until, None);
    assert!(!weapon.primary_held_past_selection);
    assert!(!weapon.secondary_held_past_selection);
    assert_eq!(weapon.reload_feedback, Default::default());
    assert_eq!(
        registry
            .get_component::<DeferredEffectComponent>(item)
            .unwrap()
            .pending
            .len(),
        1,
        "drop does not purge deferred effects; only acquisition does"
    );
    assert!(
        system.occupants.get(&item).is_some_and(|occupants| {
            occupants.contains(&PlayerId::Local(pawn)) && occupants.contains(&PlayerId::Remote(7))
        }),
        "every player already overlapping the drop point is seeded"
    );

    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[],
    );
    assert!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables
            .iter()
            .all(Option::is_none),
        "a seeded auto item is not immediately re-acquired while the player stands still"
    );
    assert!(
        registry
            .get_component::<Inventory>(standing_player)
            .unwrap()
            .wieldables
            .iter()
            .all(Option::is_none),
        "another player already at the drop point receives no fresh auto enter edge"
    );
}

// Regression: restoring a dropped mesh exposed stale held-item transform history.
#[test]
fn drop_snaps_restored_mesh_transform_history_to_resolved_position() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    let item = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 2.0, 0.0),
        TouchMode::Auto,
        7,
    );
    held_item(&mut registry, pawn, item);
    registry.snapshot_transforms();
    let descriptors = [drop_descriptor("ion", TouchMode::Auto, 0.1)];
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    let events = tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );

    assert_eq!(events.dropped_item_meshes, vec![item]);
    let resolved = registry.get_component::<Transform>(item).unwrap().position;
    for alpha in [0.0, 0.5, 1.0] {
        let presented = registry
            .interpolated_transform(item, alpha)
            .expect("the restored mesh retains transform history");
        assert!(
            presented.position.distance(resolved) < 1.0e-5,
            "drop position must be alpha-invariant on its first visible frame"
        );
    }
}

// A dropped enemy's brain accounts for the fresh mesh, so only a switch on
// it is foreign, and asks the AI to draw its state on it again.
#[test]
fn dropping_a_held_enemy_hands_its_fresh_mesh_to_the_brain() {
    use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;
    use postretro_entities::components::brain::BrainComponent;

    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    let item = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 2.0, 0.0),
        TouchMode::Auto,
        7,
    );
    let enemy = behavior_enemy_descriptor("ion");
    let mut brain = BrainComponent::from_graph(enemy.behavior.as_ref().unwrap());
    brain.clip_clock.mesh_switches = Some(4);
    registry.set_component(item, brain).unwrap();
    held_item(&mut registry, pawn, item);
    let mut descriptor = drop_descriptor("ion", TouchMode::Auto, 0.1);
    descriptor.mesh = enemy.mesh;
    let players = players(&[(PlayerId::Local(pawn), pawn)]);

    let events = tick_with_edges(
        &mut TouchSystem::default(),
        &mut registry,
        &floor_world(),
        &[descriptor],
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );

    assert_eq!(events.dropped_item_meshes, vec![item]);
    let mesh = registry.get_component::<MeshComponent>(item).unwrap();
    let fresh = mesh.animation.as_ref().expect("fixture: an animated mesh");
    let clock = &registry
        .get_component::<BrainComponent>(item)
        .unwrap()
        .clip_clock;
    assert_eq!(clock.mesh_switches, Some(fresh.switches.get()));
    assert_eq!(clock.mesh_switches, Some(0));
    assert!(clock.redraw, "the AI draws the brain's state again");
}

#[test]
fn auto_drop_reacquires_only_after_the_dropper_leaves_and_reenters() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    let item = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 2.0, 0.0),
        TouchMode::Auto,
        7,
    );
    held_item(&mut registry, pawn, item);
    let descriptors = [drop_descriptor("ion", TouchMode::Auto, 1.0)];
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );
    registry
        .set_component(
            pawn,
            Transform {
                position: Vec3::new(10.0, 2.0, 0.0),
                ..Transform::default()
            },
        )
        .unwrap();
    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[],
    );
    registry
        .set_component(
            pawn,
            Transform {
                position: Vec3::new(0.0, 2.0, 0.0),
                ..Transform::default()
            },
        )
        .unwrap();
    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[],
    );

    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(item),
        "leaving clears the drop inhibit; the later enter edge acquires the item"
    );
}

#[test]
fn adjacent_simultaneous_drops_seed_both_players_and_do_not_swap_weapons() {
    let mut registry = EntityRegistry::new();
    let first = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    let second = spawn_player(&mut registry, Vec3::new(0.1, 2.0, 0.0));
    let first_item = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 2.0, 0.0),
        TouchMode::Auto,
        7,
    );
    let second_item = spawn_item(
        &mut registry,
        "plasma",
        Vec3::new(11.0, 2.0, 0.0),
        TouchMode::Auto,
        4,
    );
    held_item(&mut registry, first, first_item);
    held_item(&mut registry, second, second_item);
    let descriptors = [
        drop_descriptor("ion", TouchMode::Auto, 1.0),
        drop_descriptor("plasma", TouchMode::Auto, 1.0),
    ];
    let players = players(&[
        (PlayerId::Local(first), first),
        (PlayerId::Remote(7), second),
    ]);
    let mut system = TouchSystem::default();

    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(first), true), (PlayerId::Remote(7), true)],
    );
    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[],
    );

    for pawn in [first, second] {
        assert!(
            registry
                .get_component::<Inventory>(pawn)
                .unwrap()
                .wieldables
                .iter()
                .all(Option::is_none),
            "occupancy seeding prevents an adjacent dropper from taking either item"
        );
    }
    for item in [first_item, second_item] {
        assert!(
            system.occupants.get(&item).is_some_and(|occupants| {
                occupants.contains(&PlayerId::Local(first))
                    && occupants.contains(&PlayerId::Remote(7))
            }),
            "each dropped item is seeded with every capsule already at its final point"
        );
    }
}

#[test]
fn zero_hp_player_remains_a_touch_occupant_and_can_drop() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    registry
        .set_component(
            pawn,
            HealthComponent {
                max: 100.0,
                current: 0.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers: Default::default(),
                contributor_ledger: Default::default(),
            },
        )
        .unwrap();
    let death = crate::scripting_systems::health::sweep_deaths(&mut registry);
    assert!(
        death.player_died,
        "the player death latches before the touch pass"
    );
    assert!(
        registry
            .get_component::<PlayerMovementComponent>(pawn)
            .is_ok(),
        "the death sweep retains the pawn capsule as the toucher"
    );

    let item = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 2.0, 0.0),
        TouchMode::Auto,
        7,
    );
    held_item(&mut registry, pawn, item);
    let descriptors = [drop_descriptor("ion", TouchMode::Auto, 1.0)];
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );
    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[],
    );

    assert!(
        system
            .occupants
            .get(&item)
            .is_some_and(|occupants| occupants.contains(&PlayerId::Local(pawn))),
        "the corpse is seeded into the dropped item's occupancy"
    );
    assert!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables
            .iter()
            .all(Option::is_none),
        "a still corpse produces no new auto enter edge"
    );
}

#[test]
fn drop_seed_suppresses_auto_but_allows_a_deliberate_press_reacquire() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    let item = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 2.0, 0.0),
        TouchMode::Press,
        7,
    );
    held_item(&mut registry, pawn, item);
    let descriptors = [drop_descriptor("ion", TouchMode::Press, 1.0)];
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );
    assert!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables
            .iter()
            .all(Option::is_none),
        "standing still after the drop does not create a fresh auto acquisition"
    );
    tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[(PlayerId::Local(pawn), true)],
        &[],
    );

    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(item),
        "a deliberate press on a later tick defeats only the automatic re-acquisition inhibit"
    );
    assert!(
        !registry
            .has_component_kind(item, ComponentKind::Touchable)
            .unwrap(),
        "deliberate re-acquisition returns the item to held state"
    );
}
