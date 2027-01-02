// Inventory slot limits: an expression that grows, shrinks, floors and clamps with
// one warning, a save over the limit, a loadout cut to `slots`, and what
// `player.weaponSlots` reads.
// See: context/lib/items.md §2

use postretro_combat_model::CarriedState;
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::ScriptCtx;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::InventoryDescriptor;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::registry::{EntityId, EntityRegistry, Transform};
use postretro_entities::slot_table::{
    NumericRange, ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_foundation::{IrNode, NumberOrIr, ResolutionMode, Seat, WeaponDescriptor};
use postretro_scripting_core::player_slots::{PlayerSlot, player_slot_value};
use postretro_test_log_capture::LogCapture;

use super::defense_parameters::DefenseParameters;
use super::inventory_slots::{evaluate_inventory_slots, free_slots_now};
use crate::scripting::builtins::wieldable_inventory::{
    compose_wieldable_inventory, release_wieldable,
};
use crate::scripting::builtins::{MapEntity, acquire_wieldable_for_test};

fn slot_record(default: f32) -> SlotRecord {
    SlotRecord::new(SlotSchema {
        slot_type: SlotType::Number,
        default: Some(SlotValue::Number(default)),
        range: Some(NumericRange {
            min: -100.0,
            max: 200.0,
        }),
        persist: true,
        readonly: false,
        ownership: SlotOwnership::Mod,
        network: ReplicationScope::OwnerPrivatePlayer,
        per_owner: true,
        accumulate: None,
    })
}

pub(super) fn empty_desc(name: &str) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        faction: None,
        tolerance: None,
        canonical_name: Some(name.to_string()),
        ghost: false,
        inventory: None,
        light: None,
        emitter: None,
        movement: None,
        npc_movement: None,
        life_states: None,
        weapon: None,
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

pub(super) fn weapon_desc(name: &str) -> EntityTypeDescriptor {
    let mut desc = empty_desc(name);
    desc.weapon = Some(WeaponDescriptor {
        secondary_route: None,
        sounds: None,
        knockback: None,
        damage: 5.0,
        pellet_count: 1,
        spread_degrees: 0.0,
        bloom_per_shot_degrees: 0.0,
        bloom_max_degrees: 0.0,
        bloom_decay_degrees_per_second: 0.0,
        bloom_decay_delay_ms: 0.0,
        movement_spread_degrees: 0.0,
        spread_vertical_bias: 0.0,
        range: 32.0,
        primary: postretro_foundation::WeaponActivationDescriptor::single(
            postretro_foundation::ActivationTrigger::Press,
            100.0,
        ),
        secondary: None,
        resolution: ResolutionMode::Hitscan,
        projectile: None,
        splash: None,
        credit_source: None,
        viewmodel: None,
        placement: None,
        viewmodel_motion: None,
        quick_melee: Default::default(),
        clips: None,
        glow: None,
        impact: None,
        muzzle_offset: None,
        ammo: None,
        heat: None,
        lower_ms: 0,
        raise_ms: 0,
        block_during_reload: None,
        damage_type: None,
        modes: Vec::new(),
        default_mode: None,
        mode_switch_ms: 0,
    });
    desc
}

fn player_desc(loadout: &[&str], slots: Option<NumberOrIr>) -> EntityTypeDescriptor {
    let mut desc = empty_desc("player");
    desc.movement = Some(crate::sim::teleport_tick_tests::trigger_movement_descriptor());
    desc.inventory = Some(InventoryDescriptor {
        loadout: loadout.iter().map(|s| (*s).to_string()).collect(),
        quick_melee: postretro_foundation::QuickMeleeChoice::Off,
        slots,
        when_full: Default::default(),
    });
    desc
}

fn placement() -> MapEntity {
    MapEntity {
        map_ordinal: None,
        classname: "player".to_string(),
        origin: glam::Vec3::ZERO,
        angles: glam::Vec3::ZERO,
        key_values: Default::default(),
        tags: Vec::new(),
    }
}

pub(super) fn provenance(name: &str) -> DescriptorProvenance {
    DescriptorProvenance {
        canonical_name: name.to_string(),
        owned_components: Default::default(),
        map_overrides: Default::default(),
        spawn_path: DescriptorSpawnPath::MapPlacement,
    }
}

pub(super) fn spawn_world_weapon(reg: &mut EntityRegistry, name: &str) -> EntityId {
    let id = reg.spawn(Transform::default());
    let desc = weapon_desc(name);
    let weapon = WeaponComponent::from_descriptor(desc.weapon.as_ref().unwrap());
    reg.set_component(id, weapon).unwrap();
    reg.set_component(id, provenance(name)).unwrap();
    id
}

#[test]
fn over_limit_save_restores_all_and_blocks_acquisition_until_below_slots() {
    let ctx = ScriptCtx::new();
    let mut descriptors = vec![player_desc(&[], Some(NumberOrIr::Literal(2.0)))];
    for name in ["w0", "w1", "w2", "w3"] {
        descriptors.push(weapon_desc(name));
    }
    ctx.data_registry
        .borrow_mut()
        .replace_entity_types(descriptors.clone());
    DefenseParameters::install(&ctx);

    let mut carried = CarriedState::default();
    carried.wieldables[0] = Some("w0".to_string());
    carried.wieldables[1] = Some("w1".to_string());
    carried.wieldables[2] = Some("w2".to_string());
    carried.active_slot = 0;

    let mut reg = ctx.registry.borrow_mut();
    let pawn = reg.spawn(Transform::default());
    compose_wieldable_inventory(
        &mut reg,
        pawn,
        &descriptors[0],
        &placement(),
        &descriptors,
        Some(&carried),
    );
    let inv = reg.get_component::<Inventory>(pawn).unwrap();
    assert_eq!(inv.max_slots, 2);
    assert_eq!(inv.occupied_wieldable_count(), 3);
    assert_eq!(free_slots_now(&reg, pawn), 0);
    assert_eq!(
        player_slot_value(&reg, PlayerSlot::WeaponSlotsCurrent, pawn),
        Some(SlotValue::Number(3.0))
    );
    assert_eq!(
        player_slot_value(&reg, PlayerSlot::WeaponSlotsMax, pawn),
        Some(SlotValue::Number(2.0))
    );

    // 3 carried >= 2 slots: acquiring w3 is blocked.
    let w3 = spawn_world_weapon(&mut reg, "w3");
    assert_eq!(acquire_wieldable_for_test(&mut reg, pawn, w3), None);

    // Dropping one brings count to 2 (still equal to max_slots=2): still blocked.
    assert!(release_wieldable(&mut reg, pawn, 2).is_some());
    assert_eq!(acquire_wieldable_for_test(&mut reg, pawn, w3), None);

    // Dropping a second brings count to 1 < 2: acquisition succeeds!
    assert!(release_wieldable(&mut reg, pawn, 1).is_some());
    assert!(acquire_wieldable_for_test(&mut reg, pawn, w3).is_some());
    assert_eq!(
        player_slot_value(&reg, PlayerSlot::WeaponSlotsCurrent, pawn),
        Some(SlotValue::Number(2.0))
    );
}

#[test]
fn expression_growth_shrink_retention_floor_rounding_and_clamp_warning() {
    let capture = LogCapture::start();
    let ctx = ScriptCtx::new();
    ctx.slot_table
        .borrow_mut()
        .insert("skills.cap".to_string(), slot_record(2.9))
        .unwrap();
    let slots_expr = NumberOrIr::Ir(IrNode::Input {
        name: "skills.cap".to_string(),
        owner: None,
    });
    let mut descriptors = vec![player_desc(&[], Some(slots_expr))];
    for name in ["w0", "w1", "w2", "w3"] {
        descriptors.push(weapon_desc(name));
    }
    ctx.data_registry
        .borrow_mut()
        .replace_entity_types(descriptors.clone());
    DefenseParameters::install(&ctx);

    let pawn = {
        let mut reg = ctx.registry.borrow_mut();
        let pawn = reg.spawn(Transform::default());
        reg.set_component(pawn, super::tests::trigger_movement())
            .unwrap();
        reg.set_component(pawn, provenance("player")).unwrap();
        reg.bind_pawn_seat(pawn, Seat(0));
        compose_wieldable_inventory(
            &mut reg,
            pawn,
            &descriptors[0],
            &placement(),
            &descriptors,
            None,
        );
        pawn
    };

    // 2.9 floors to 2.
    {
        let mut reg = ctx.registry.borrow_mut();
        let inv = reg.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inv.max_slots, 2);

        let w0 = spawn_world_weapon(&mut reg, "w0");
        let w1 = spawn_world_weapon(&mut reg, "w1");
        let w2 = spawn_world_weapon(&mut reg, "w2");
        assert!(acquire_wieldable_for_test(&mut reg, pawn, w0).is_some());
        assert!(acquire_wieldable_for_test(&mut reg, pawn, w1).is_some());
        assert_eq!(acquire_wieldable_for_test(&mut reg, pawn, w2), None);

        // Grow to 3.7 -> floors to 3, allowing w2.
        ctx.slot_table
            .borrow_mut()
            .get_mut("skills.cap")
            .unwrap()
            .set_per_seat_value(Seat(0), SlotValue::Number(3.7));
        evaluate_inventory_slots(&mut reg);
        assert_eq!(reg.get_component::<Inventory>(pawn).unwrap().max_slots, 3);
        assert_eq!(
            player_slot_value(&reg, PlayerSlot::WeaponSlotsMax, pawn),
            Some(SlotValue::Number(3.0))
        );
        assert!(acquire_wieldable_for_test(&mut reg, pawn, w2).is_some());

        // Shrink to 0.0 -> clamps to 1 with ONE warning and drops none of the 3 carried weapons.
        ctx.slot_table
            .borrow_mut()
            .get_mut("skills.cap")
            .unwrap()
            .set_per_seat_value(Seat(0), SlotValue::Number(0.0));
        evaluate_inventory_slots(&mut reg);
        evaluate_inventory_slots(&mut reg);
        let inv = reg.get_component::<Inventory>(pawn).unwrap();
        assert_eq!(inv.max_slots, 1);
        assert_eq!(inv.occupied_wieldable_count(), 3);

        // Grow to 99.0 -> clamps to 64.
        ctx.slot_table
            .borrow_mut()
            .get_mut("skills.cap")
            .unwrap()
            .set_per_seat_value(Seat(0), SlotValue::Number(99.0));
        evaluate_inventory_slots(&mut reg);
        assert_eq!(reg.get_component::<Inventory>(pawn).unwrap().max_slots, 64);
    }
    capture.assert_logged_once(log::Level::Warn, "clamping to 1");
    capture.assert_not_logged(log::Level::Warn, "clamping to 64");
}

#[test]
fn loadout_longer_than_slots_truncates_and_warns_once() {
    let capture = LogCapture::start();
    let descriptors = vec![
        player_desc(&["w0", "w1", "w2", "w3"], Some(NumberOrIr::Literal(2.0))),
        weapon_desc("w0"),
        weapon_desc("w1"),
        weapon_desc("w2"),
        weapon_desc("w3"),
    ];
    let mut reg = EntityRegistry::new();
    let pawn = reg.spawn(Transform::default());
    compose_wieldable_inventory(
        &mut reg,
        pawn,
        &descriptors[0],
        &placement(),
        &descriptors,
        None,
    );
    let inv = reg.get_component::<Inventory>(pawn).unwrap();
    assert_eq!(inv.max_slots, 2);
    assert_eq!(inv.occupied_wieldable_count(), 2);
    capture.assert_logged_once(
        log::Level::Warn,
        "loadout lists 4 weapons, exceeding `inventory.slots` (2); keeping the first 2",
    );
}
