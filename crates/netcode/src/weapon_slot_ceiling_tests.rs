// Weapon slot ceiling (AC 27 local, save, vault-charge, and tuning slice):
// default `slots = 10` blocks an 11th weapon; `slots = 64` reaches slot 63 by
// cycling, spares vault charge on slot 63 and quick slot 128, survives
// `LoadoutRecord` save/restore, and round-trips through `TuningPayload`.

use postretro_combat_model::{CarriedState, EnvironmentTuning, TuningPayload};
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::inventory::{
    Inventory, QUICK_MELEE_SLOT, START_SLOT_CAPACITY, WIELDABLE_SLOT_CAPACITY,
};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::InventoryDescriptor;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::registry::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{
    ActivationCharge, ActivationLane, ActivationTrigger, ChargeInterrupts, NumberOrIr,
    QuickMeleeChoice, ResolutionMode, WeaponActivationDescriptor, WeaponDescriptor,
};

use crate::scripting::builtins::{
    MapEntity, acquire_wieldable_for_test, compose_wieldable_inventory_for_test,
};
use crate::scripting::save_files::LoadoutRecord;
use crate::weapon::pawn_gate::VaultSparedCharges;

fn empty_desc(name: &str) -> EntityTypeDescriptor {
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

fn charge_weapon_desc(name: &str) -> EntityTypeDescriptor {
    let mut primary = WeaponActivationDescriptor::single(ActivationTrigger::Press, 120.0);
    primary.charge = Some(ActivationCharge {
        min_ms: 50.0,
        full_ms: 400.0,
        interrupted_by: Some(ChargeInterrupts {
            vault: false,
            quick_melee: true,
        }),
        view: None,
        body: None,
    });
    let mut desc = empty_desc(name);
    desc.weapon = Some(WeaponDescriptor {
        secondary_route: None,
        sounds: None,
        knockback: None,
        damage: 10.0,
        pellet_count: 1,
        spread_degrees: 0.0,
        bloom_per_shot_degrees: 0.0,
        bloom_max_degrees: 0.0,
        bloom_decay_degrees_per_second: 0.0,
        bloom_decay_delay_ms: 0.0,
        movement_spread_degrees: 0.0,
        spread_vertical_bias: 0.0,
        range: 64.0,
        primary,
        secondary: None,
        resolution: ResolutionMode::Hitscan,
        projectile: None,
        splash: None,
        credit_source: None,
        viewmodel: None,
        placement: None,
        viewmodel_motion: None,
        quick_melee: QuickMeleeChoice::Omitted,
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

fn spawn_weapon(reg: &mut EntityRegistry, name: &str) -> EntityId {
    let id = reg.spawn(Transform::default());
    let desc = charge_weapon_desc(name);
    let comp = WeaponComponent::from_descriptor(desc.weapon.as_ref().unwrap());
    reg.set_component(id, comp).unwrap();
    reg.set_component(
        id,
        DescriptorProvenance {
            canonical_name: name.to_string(),
            owned_components: Default::default(),
            map_overrides: Default::default(),
            spawn_path: DescriptorSpawnPath::MapPlacement,
        },
    )
    .unwrap();
    id
}

fn player_desc(slots: Option<NumberOrIr>) -> EntityTypeDescriptor {
    let mut desc = empty_desc("player");
    desc.inventory = Some(InventoryDescriptor {
        loadout: Vec::new(),
        quick_melee: QuickMeleeChoice::Off,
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

#[test]
fn default_ten_and_sixty_fourth_slot_cycle_fire_vault_charge_save_and_tuning() {
    assert_eq!(WIELDABLE_SLOT_CAPACITY, 64);
    assert_eq!(START_SLOT_CAPACITY, 129);

    // 1. Default omitted `slots`: holds 10 weapons, blocks 11th.
    let mut reg = EntityRegistry::new();
    let default_pawn = reg.spawn(Transform::default());
    let p_default = player_desc(None);
    compose_wieldable_inventory_for_test(
        &mut reg,
        default_pawn,
        &placement(),
        std::slice::from_ref(&p_default),
        &p_default,
        None,
    );
    for i in 0..10 {
        let w = spawn_weapon(&mut reg, &format!("w{i}"));
        assert_eq!(
            acquire_wieldable_for_test(&mut reg, default_pawn, w),
            Some(i)
        );
    }
    let w10 = spawn_weapon(&mut reg, "w10");
    assert_eq!(
        acquire_wieldable_for_test(&mut reg, default_pawn, w10),
        None
    );

    // 2. `slots: 64`: fills all 64 slots, reaches slot 63 by cycling, spares vault
    // charge on slot 63 (primary) and quick start slot 128.
    let names: Vec<String> = (0..64).map(|i| format!("gun_{i}")).collect();
    let mut descriptors = vec![player_desc(Some(NumberOrIr::Literal(64.0)))];
    for name in &names {
        descriptors.push(charge_weapon_desc(name));
    }
    let pawn = reg.spawn(Transform::default());
    compose_wieldable_inventory_for_test(
        &mut reg,
        pawn,
        &placement(),
        &descriptors,
        &descriptors[0],
        None,
    );
    for name in &names {
        let w = spawn_weapon(&mut reg, name);
        assert!(acquire_wieldable_for_test(&mut reg, pawn, w).is_some());
    }
    let mut inv = reg.get_component::<Inventory>(pawn).unwrap().clone();
    assert_eq!(inv.max_slots, 64);
    assert_eq!(inv.occupied_wieldable_count(), 64);
    inv.active_slot = 63;
    reg.set_component(pawn, inv.clone()).unwrap();
    assert!(inv.active_wieldable().is_some());

    // Vault charge sparing across all 64 wieldable slots and all 65 quick slots.
    let spared = VaultSparedCharges::of_pawn(&reg, pawn);
    assert!(spared.spares(0, ActivationLane::Primary));
    assert!(spared.spares(63, ActivationLane::Primary));
    assert!(!spared.spares(63, ActivationLane::Secondary));
    let with_quick = spared
        .with(QUICK_MELEE_SLOT as u8, ActivationLane::Quick)
        .with((START_SLOT_CAPACITY - 1) as u8, ActivationLane::Quick);
    assert!(with_quick.spares(QUICK_MELEE_SLOT as u8, ActivationLane::Quick));
    assert!(with_quick.spares((START_SLOT_CAPACITY - 1) as u8, ActivationLane::Quick));
    assert!(!with_quick.spares((QUICK_MELEE_SLOT + 1) as u8, ActivationLane::Quick));

    // 3. Save/restore round-trip via LoadoutRecord preserves all 64 slots + active_slot 63.
    let mut carried = CarriedState::default();
    for (i, name) in names.iter().enumerate() {
        carried.wieldables[i] = Some(name.clone());
    }
    carried.active_slot = 63;
    let record = LoadoutRecord::from_carried(Some(&carried));
    assert_eq!(record.wieldables.len(), 64);
    let mut warnings = Vec::new();
    let restored = record.to_carried(&mut warnings).expect("non-empty loadout");
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(restored.active_slot, 63);
    assert_eq!(restored.wieldables[63].as_deref(), Some("gun_63"));

    // 4. Full TuningPayload carries and round-trips slot 63 cleanly.
    let env = EnvironmentTuning {
        level_gravity: -9.81,
        fluids: Default::default(),
        status_names: Vec::new(),
    };
    let payload: TuningPayload =
        crate::tuning_payload_for_pawn(&reg, pawn, &descriptors, None, &env, &[], 0);
    assert_eq!(
        payload.wieldables[63]
            .as_ref()
            .map(|r| r.canonical_name.as_str()),
        Some("gun_63")
    );
    let encoded = crate::tuning_payload::encode_tuning_payload(&payload);
    let decoded = crate::tuning_payload::decode_tuning_payload(&encoded).unwrap();
    assert_eq!(decoded, payload);
}
