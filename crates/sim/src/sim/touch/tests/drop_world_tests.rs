use std::collections::HashSet;

use glam::Vec3;
use log::Level;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{
    AmmoReserve, ComponentKind, DescriptorProvenance, EntityId, EntityRegistry, TouchMode,
    Transform,
};
use postretro_foundation::{PlayerMovementComponent, Seat};
use postretro_netcode::SeatTable;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::collision::{CollisionWorld, SKIN_DISTANCE, sphere_fits_world};
use crate::scripting::builtins::wieldable_inventory::compose_wieldable_inventory_from_slots;
use crate::scripting::map_entity::MapEntity;

#[test]
fn pickup_and_drop_preserve_every_reserve_balance_including_explicit_zeroes() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    use crate::scripting_systems::health::is_damage_target_eligible;
    use crate::scripting_systems::hit_zones::{HitZoneStore, nearest_entity_hit};
    use postretro_entities::components::health::HealthComponent;
    use postretro_scripting_core::data_descriptors::{HealthDescriptor, HitboxDescriptor};

    let mut descriptor = drop_descriptor("ion", TouchMode::Auto, 1.0);
    descriptor.health = Some(HealthDescriptor {
        max: 80.0,
        hitbox: Some(HitboxDescriptor {
            half_extents: [0.3; 3],
            offset: None,
        }),
        zone_multipliers: Default::default(),
        ..Default::default()
    });
    let descriptors = [descriptor];
    crate::scripting::builtins::apply_data_archetype_dispatch(
        &[crate::scripting::builtins::MapEntity {
            map_ordinal: None,
            classname: "ion".into(),
            origin: Vec3::ZERO,
            angles: Vec3::ZERO,
            key_values: Default::default(),
            tags: vec![],
        }],
        &descriptors,
        &Default::default(),
        &mut registry,
        None,
    );
    let item = registry
        .iter_with_kind(ComponentKind::Touchable)
        .next()
        .unwrap()
        .0;
    let mut health = registry
        .get_component::<HealthComponent>(item)
        .unwrap()
        .clone();
    health.current = 37.0;
    registry.set_component(item, health.clone()).unwrap();
    let mut weapon = registry
        .get_component::<WeaponComponent>(item)
        .unwrap()
        .clone();
    weapon.magazine = 3;
    weapon.cooldown_remaining_ms = 87.0;
    registry.set_component(item, weapon.clone()).unwrap();
    let store = HitZoneStore::new();
    let ray = |registry: &EntityRegistry| {
        let position = registry.get_component::<Transform>(item).unwrap().position;
        nearest_entity_hit(
            registry,
            &store,
            0.0,
            position + Vec3::Z * 5.0,
            -Vec3::Z,
            10.0,
            0.0,
        )
    };
    assert_eq!(ray(&registry).unwrap().target, item);
    assert!(is_damage_target_eligible(&registry, item));
    let mut reserve = AmmoReserve::default();
    reserve.credit("cells", 11);
    reserve.set_exact("rockets", 0);
    registry.set_component(pawn, reserve).unwrap();
    let reserve_before = registry
        .get_component::<AmmoReserve>(pawn)
        .unwrap()
        .balances()
        .map(|(ammo_type, amount)| (ammo_type.to_owned(), amount))
        .collect::<Vec<_>>();
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    tick(&mut system, &mut registry, &players, &[]);
    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(item),
        "the reserve assertion covers a genuine pickup before the drop"
    );
    assert_eq!(registry.inventory_owner(item), Some((pawn, 0)));
    assert!(ray(&registry).is_none());
    assert!(!is_damage_target_eligible(&registry, item));
    assert_eq!(
        registry.get_component::<HealthComponent>(item).unwrap(),
        &health
    );
    let before_drop_position = registry.get_component::<Transform>(item).unwrap().position;
    let dropped = tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );

    assert_eq!(dropped.dropped_item_meshes, [item]);
    assert_eq!(registry.inventory_owner(item), None);
    assert!(
        registry
            .get_component::<Transform>(item)
            .unwrap()
            .position
            .distance(before_drop_position)
            > 0.5
    );
    assert_eq!(ray(&registry).unwrap().target, item);
    assert!(is_damage_target_eligible(&registry, item));
    assert_eq!(
        registry.get_component::<HealthComponent>(item).unwrap(),
        &health
    );
    let after = registry.get_component::<WeaponComponent>(item).unwrap();
    assert_eq!(after.magazine, weapon.magazine);
    assert!((after.cooldown_remaining_ms - weapon.cooldown_remaining_ms).abs() < f32::EPSILON);
    assert_eq!(after.heat, weapon.heat);
    assert_eq!(after.cell, weapon.cell);
    assert_eq!(
        registry
            .get_component::<AmmoReserve>(pawn)
            .unwrap()
            .balances()
            .map(|(ammo_type, amount)| (ammo_type.to_owned(), amount))
            .collect::<Vec<_>>(),
        reserve_before,
        "acquiring then dropping moves only the wieldable instance, never pawn-owned reserves"
    );
}

#[test]
fn acquired_wieldable_carries_its_provenance_and_magazine_across_level_unload() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::ZERO);
    let item = spawn_item(&mut registry, "ion", Vec3::ZERO, TouchMode::Auto, 5);
    let mut touch_system = TouchSystem::default();

    tick(
        &mut touch_system,
        &mut registry,
        &players(&[(PlayerId::Local(pawn), pawn)]),
        &[],
    );
    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(item),
        "the later carry harvest reads the instance acquired by the touch pass"
    );
    let mut seats = SeatTable::local_only();
    seats.bind_pawn(&mut registry, Seat(0), pawn);
    seats.harvest_pawn(&registry, pawn, &[]);
    let carried = seats
        .carried_state(Seat(0))
        .expect("the level-transition ledger harvests the acquired inventory")
        .clone();

    assert_eq!(carried.wieldables[0].as_deref(), Some("ion"));
    assert_eq!(carried.magazines[0], Some(5));
    registry.clear_for_level_unload();
    seats.clear_pawn_bindings_for_level_unload(&mut registry);

    let mut next_level = EntityRegistry::new();
    let next_pawn = next_level.spawn(Transform::default());
    let placement = MapEntity {
        map_ordinal: None,
        classname: "player_spawn".to_string(),
        origin: Vec3::ZERO,
        angles: Vec3::ZERO,
        key_values: Default::default(),
        tags: Vec::new(),
    };
    let descriptors = [drop_descriptor("ion", TouchMode::Auto, 1.0)];
    compose_wieldable_inventory_from_slots(
        &mut next_level,
        next_pawn,
        &placement,
        &descriptors,
        &carried.wieldables,
        Some(&carried),
        None,
    );

    let restored = next_level
        .get_component::<Inventory>(next_pawn)
        .unwrap()
        .wieldables[0]
        .expect("the carried slot materializes on the next level");
    assert_eq!(
        next_level
            .get_component::<DescriptorProvenance>(restored)
            .unwrap()
            .canonical_name,
        "ion"
    );
    assert_eq!(
        next_level
            .get_component::<WeaponComponent>(restored)
            .unwrap()
            .magazine,
        5,
        "the carried instance's live magazine survives the descriptor respawn"
    );
}

/// A held item keeps its own rotation through the drop, so a loadout
/// weapon must spawn in the model frame: dropped, it faces the way a
/// pickup placed at its pawn's start yaw does, front along the map arrow.
#[test]
fn dropped_loadout_weapon_faces_like_a_placed_pickup() {
    let yaw_90 = Vec3::new(0.0, std::f32::consts::FRAC_PI_2, 0.0);
    let start = MapEntity {
        map_ordinal: None,
        classname: "player_spawn".to_string(),
        origin: Vec3::new(0.0, 2.0, 0.0),
        angles: yaw_90,
        key_values: Default::default(),
        tags: Vec::new(),
    };
    let descriptors = [drop_descriptor("ion", TouchMode::Press, 0.1)];
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, start.origin);
    let mut pawn_transform = *registry.get_component::<Transform>(pawn).unwrap();
    pawn_transform.rotation = start.rotation_quat();
    registry.set_component(pawn, pawn_transform).unwrap();
    let slots = std::array::from_fn(|slot| (slot == 0).then(|| "ion".to_string()));
    compose_wieldable_inventory_from_slots(
        &mut registry,
        pawn,
        &start,
        &descriptors,
        &slots,
        None,
        None,
    );
    let loadout = registry
        .get_component::<Inventory>(pawn)
        .unwrap()
        .active_wieldable()
        .expect("the loadout slot materializes");

    let pickup_placement = MapEntity {
        classname: "ion".to_string(),
        origin: Vec3::new(30.0, 0.5, 30.0),
        ..start.clone()
    };
    crate::scripting::builtins::data_archetype::apply_data_archetype_dispatch(
        std::slice::from_ref(&pickup_placement),
        &descriptors,
        &HashSet::new(),
        &mut registry,
        None,
    );
    let (pickup, _) = registry
        .iter_with_kind(ComponentKind::Touchable)
        .next()
        .expect("the map-placed pickup spawns touchable");
    assert_ne!(pickup, loadout);

    let mut system = TouchSystem::default();
    let events = tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &descriptors,
        &players(&[(PlayerId::Local(pawn), pawn)]),
        &[],
        &[(PlayerId::Local(pawn), true)],
    );
    assert_eq!(events.dropped_item_meshes, vec![loadout]);

    let dropped = registry
        .get_component::<Transform>(loadout)
        .unwrap()
        .rotation;
    let placed = registry
        .get_component::<Transform>(pickup)
        .unwrap()
        .rotation;
    assert!(
        dropped.abs_diff_eq(placed, 1e-6),
        "dropped {dropped:?} vs placed {placed:?}"
    );
    // Map yaw 90 is engine `-X`; the model's `+Z` front points along it.
    let front = dropped * Vec3::Z;
    assert!(front.abs_diff_eq(Vec3::NEG_X, 1e-6), "model front {front}");
}

// Regression: dropping the lowering weapon of an in-flight switch left the
// switch target set on an Idle weapon, so the switch never finished and the
// target slot could not be selected again.
#[test]
fn drop_mid_lower_holds_the_switch_target_idle_and_allows_a_normal_next_switch() {
    use crate::collision::CollisionWorld as World;
    use crate::scripting_systems::hit_zones::HitZoneStore;
    use crate::sim::weapon_stage::run_local_weapon_command;
    use crate::weapon::{FireButtonState, WeaponFireCommand};
    use std::cell::RefCell;
    use std::rc::Rc;

    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    let mut items = Vec::new();
    let mut inventory = Inventory::default();
    for (slot, wieldable) in inventory.wieldables[..3].iter_mut().enumerate() {
        let item = spawn_item(
            &mut registry,
            "ion",
            Vec3::new(10.0 + slot as f32, 2.0, 0.0),
            TouchMode::Auto,
            3,
        );
        let _ = registry.remove_component::<TouchableComponent>(item);
        let _ = registry.remove_component::<MeshComponent>(item);
        let mut component = registry
            .get_component::<WeaponComponent>(item)
            .unwrap()
            .clone();
        component.lower_ms = 100;
        component.raise_ms = 50;
        registry.set_component(item, component).unwrap();
        *wieldable = Some(item);
        items.push(item);
    }
    registry.set_component(pawn, inventory).unwrap();
    let registry = Rc::new(RefCell::new(registry));
    let command = WeaponFireCommand {
        button: FireButtonState {
            pressed: false,
            active: false,
        },
        aim_origin: Vec3::ZERO,
        aim_direction: Vec3::NEG_Z,
        can_fire: true,
    };
    let run = |select_slot, tick_dt| {
        let mut no_impact = |_: &mut EntityRegistry| {};
        run_local_weapon_command(
            &registry,
            Some(pawn),
            false,
            select_slot,
            &command,
            false,
            &World::default(),
            &HitZoneStore::new(),
            0.0,
            tick_dt,
            &mut no_impact,
        )
    };

    // A -> B starts lowering A; the lower is far from finished.
    let _ = run(Some(1), 0.016);
    {
        let registry = registry.borrow();
        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.active_slot, 0);
        assert_eq!(inventory.switch_target, Some(1));
        assert_eq!(inventory.switch_origin, Some(0));
        assert_eq!(
            registry
                .get_component::<WeaponComponent>(items[0])
                .unwrap()
                .state,
            WieldableState::Lowering
        );
    }

    // Drop before the lower finishes, through the real touch tick.
    let descriptors = [drop_descriptor("ion", TouchMode::Auto, 1.0)];
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();
    let events = tick_with_edges(
        &mut system,
        &mut registry.borrow_mut(),
        &floor_world(),
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );
    assert_eq!(events.repointed_pawns, vec![pawn]);
    {
        let registry = registry.borrow();
        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.wieldables[0], None);
        assert_eq!(
            registry
                .get_component::<WeaponComponent>(items[0])
                .unwrap()
                .state,
            WieldableState::Idle,
            "the dropped weapon does not rest in the world mid-lower"
        );
        assert_eq!(inventory.active_slot, 1, "the drop holds the switch target");
        assert_eq!(inventory.switch_target, None);
        assert_eq!(inventory.switch_origin, None);
        let held = registry.get_component::<WeaponComponent>(items[1]).unwrap();
        assert_eq!(held.state, WieldableState::Idle, "a drop starts no raise");
    }

    // The next selection starts a normal switch and completes it.
    let _ = run(Some(2), 0.016);
    {
        let registry = registry.borrow();
        let inventory = registry.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inventory.active_slot, 1);
        assert_eq!(inventory.switch_target, Some(2));
        assert_eq!(inventory.switch_origin, Some(1));
        assert_eq!(
            registry
                .get_component::<WeaponComponent>(items[1])
                .unwrap()
                .state,
            WieldableState::Lowering
        );
    }
    let _ = run(None, 0.2);
    let registry = registry.borrow();
    let inventory = registry.get_component::<Inventory>(pawn).unwrap();
    assert_eq!(inventory.active_slot, 2);
    assert_eq!(inventory.switch_target, None);
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(items[2])
            .unwrap()
            .state,
        WieldableState::Raising
    );
}

#[test]
fn drop_refuses_non_touchable_descriptor_without_releasing_and_warns_once() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    let item = spawn_item(
        &mut registry,
        "sealed",
        Vec3::new(10.0, 2.0, 0.0),
        TouchMode::Auto,
        7,
    );
    held_item(&mut registry, pawn, item);
    let mut descriptor = drop_descriptor("sealed", TouchMode::Auto, 1.0);
    descriptor.touchable = None;
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();
    let capture = LogCapture::start();

    for _ in 0..2 {
        tick_with_edges(
            &mut system,
            &mut registry,
            &floor_world(),
            &[descriptor.clone()],
            &players,
            &[],
            &[(PlayerId::Local(pawn), true)],
        );
    }

    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(item)
    );
    capture.assert_logged_once(Level::Warn, "descriptor has no touchable block");
}

// Regression: drop repointed the active slot while the pawn's declared
// profile refused weapon switching.
#[test]
fn drop_takes_the_switch_weapon_gate_and_undeclared_pawns_still_drop() {
    for switch_weapon in [Some(false), Some(true), None] {
        let mut registry = EntityRegistry::new();
        let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
        if let Some(switch_weapon) = switch_weapon {
            let mut movement = registry
                .get_component::<PlayerMovementComponent>(pawn)
                .unwrap()
                .clone();
            let profile = postretro_foundation::LifeStateProfile {
                switch_weapon,
                ..Default::default()
            };
            postretro_foundation::enter_life_state(&mut movement, 0, &profile, 0);
            registry.set_component(pawn, movement).unwrap();
        }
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

        let events = tick_with_edges(
            &mut TouchSystem::default(),
            &mut registry,
            &floor_world(),
            &descriptors,
            &players,
            &[],
            &[(PlayerId::Local(pawn), true)],
        );

        let held = registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0];
        if switch_weapon == Some(false) {
            assert_eq!(held, Some(item), "a refused drop keeps the weapon held");
            assert!(events.repointed_pawns.is_empty());
        } else {
            assert_eq!(held, None, "switchWeapon {switch_weapon:?} drops");
            assert_eq!(events.repointed_pawns, vec![pawn]);
        }
    }
}

#[test]
fn drop_with_empty_inventory_is_a_silent_noop() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 2.0, 0.0));
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    let events = tick_with_edges(
        &mut system,
        &mut registry,
        &floor_world(),
        &[],
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );

    assert!(events.repointed_pawns.is_empty());
    assert!(events.dropped_item_meshes.is_empty());
    assert_eq!(
        registry.get_component::<Inventory>(pawn).unwrap(),
        &Inventory::default()
    );
}

#[test]
fn drop_ignores_wall_behind_pawn_when_forward_floor_is_clear() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 1.2, 0.0));
    let item = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 1.2, 0.0),
        TouchMode::Auto,
        7,
    );
    held_item(&mut registry, pawn, item);
    let world = CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-100.0, 0.0, -100.0),
            Vec3::new(100.0, 0.0, -100.0),
            Vec3::new(100.0, 0.0, 100.0),
            Vec3::new(-100.0, 0.0, 100.0),
            Vec3::new(-2.0, 0.0, 0.25),
            Vec3::new(2.0, 0.0, 0.25),
            Vec3::new(0.0, 3.0, 0.25),
        ],
        vec![[0, 1, 2], [0, 2, 3], [4, 5, 6]],
    );
    let descriptors = [drop_descriptor("ion", TouchMode::Auto, 0.1)];
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    tick_with_edges(
        &mut system,
        &mut registry,
        &world,
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );

    let position = registry.get_component::<Transform>(item).unwrap().position;
    assert!(
        position.distance(Vec3::new(0.0, 0.1 + SKIN_DISTANCE, -1.0)) < 1.0e-5,
        "a wall behind the pawn cannot reject the valid forward floor placement"
    );
    assert!(sphere_fits_world(&world, position, 0.1));
    assert!(
        !system
            .occupants
            .get(&item)
            .is_some_and(|occupants| occupants.contains(&PlayerId::Local(pawn))),
        "the dropper is not seeded when the final forward pickup sphere does not overlap it"
    );
    tick_with_edges(
        &mut system,
        &mut registry,
        &world,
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
        "the item remains in the world because the player is outside its final pickup sphere"
    );
}

#[test]
fn drop_without_a_forward_walkable_floor_keeps_inventory_unchanged() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 1.2, 0.0));
    let item = spawn_item(
        &mut registry,
        "ion",
        Vec3::new(10.0, 1.2, 0.0),
        TouchMode::Auto,
        7,
    );
    held_item(&mut registry, pawn, item);
    let mut before = registry
        .get_component::<WeaponComponent>(item)
        .unwrap()
        .clone();
    let cursor = postretro_foundation::ActivationCursor {
        token: postretro_foundation::ActivationToken {
            start_tick: 12,
            lane: postretro_foundation::ActivationLane::Primary,
        },
        pawn: pawn.to_raw(),
        accepted_tick: 12,
        last_real_tick: 13,
        last_advanced_tick: Some(13),
        phase: postretro_foundation::ActivationPhase::Executing,
        step: 2,
        ordinal: 1,
        due_tick: 20,
        charge: 1.0,
        mode: None,
        strike: None,
    };
    before.state = WieldableState::Executing(cursor);
    before.cooldown_remaining_ms = 87.0;
    registry.set_component(item, before.clone()).unwrap();
    let descriptors = [drop_descriptor("ion", TouchMode::Auto, 0.1)];
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    let events = tick_with_edges(
        &mut system,
        &mut registry,
        &CollisionWorld::default(),
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );

    assert_eq!(events.repointed_pawns, Vec::<EntityId>::new());
    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(item),
        "without a valid forward floor, release must not run"
    );
    assert!(
        !registry
            .has_component_kind(item, ComponentKind::Touchable)
            .unwrap(),
        "the held item stays out of world touch evaluation"
    );
    assert_eq!(
        registry.get_component::<WeaponComponent>(item).unwrap(),
        &before,
        "a failed physical drop does not cancel or refund the live execution"
    );
}

#[test]
fn drop_rejects_non_walkable_forward_floor_and_keeps_inventory_held() {
    let mut registry = EntityRegistry::new();
    let pawn = spawn_player(&mut registry, Vec3::new(0.0, 1.2, 0.0));
    let item_position = Vec3::new(10.0, 1.2, 0.0);
    let item = spawn_item(&mut registry, "ion", item_position, TouchMode::Auto, 7);
    held_item(&mut registry, pawn, item);
    let slope = 2.0_f32;
    let surface_y = |x: f32| slope * x;
    let world = CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-100.0, surface_y(-100.0), -100.0),
            Vec3::new(100.0, surface_y(100.0), -100.0),
            Vec3::new(100.0, surface_y(100.0), 100.0),
            Vec3::new(-100.0, surface_y(-100.0), 100.0),
        ],
        vec![[0, 2, 1], [0, 3, 2]],
    );
    let descriptors = [drop_descriptor("ion", TouchMode::Auto, 0.1)];
    let players = players(&[(PlayerId::Local(pawn), pawn)]);
    let mut system = TouchSystem::default();

    let events = tick_with_edges(
        &mut system,
        &mut registry,
        &world,
        &descriptors,
        &players,
        &[],
        &[(PlayerId::Local(pawn), true)],
    );

    assert!(events.dropped_item_meshes.is_empty());
    assert_eq!(
        registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[0],
        Some(item),
        "a non-walkable forward floor must not release the held item"
    );
    assert!(
        registry
            .get_component::<Transform>(item)
            .unwrap()
            .position
            .distance(item_position)
            < 1.0e-5,
        "a rejected floor leaves the held item's transform unchanged"
    );
    assert!(
        !registry
            .has_component_kind(item, ComponentKind::Touchable)
            .unwrap(),
        "the held item stays out of world touch evaluation"
    );
}
