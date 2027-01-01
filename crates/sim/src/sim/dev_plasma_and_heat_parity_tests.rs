// Dev plasma rifle parity with the retired cell weapon (20 shots, 600 ms delay,
// 25/s refill = 4.6 s total) and unchanged heat behavior (AC 21).
// See: context/lib/items.md §1

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::WeaponDescriptor;
use postretro_entities::registry::{EntityRegistry, Transform};
use postretro_foundation::NumberOrIr;
use postretro_foundation::resources::{
    ResourceDeclaration, ResourceRefillDeclaration, ResourceVocabulary,
};

use super::resource_parameters::tick_carrier_resources;
use super::tests::{run_local_only_tick, sim_command, trigger_movement};

const DT: f32 = 1.0 / 60.0;

#[test]
fn plasma_rifle_shots_and_refill_match_retired_cell_and_heat_unchanged() {
    let vocab = Arc::new(ResourceVocabulary {
        resources: vec![ResourceDeclaration {
            name: "plasma".to_string(),
            max: NumberOrIr::Literal(100.0),
            refill: Some(ResourceRefillDeclaration {
                per_second: NumberOrIr::Literal(25.0),
                delay_ms: NumberOrIr::Literal(600.0),
            }),
        }],
    });
    let plasma_desc: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 10.0,
        "range": 96.0,
        "resolution": "hitscan",
        "primary": { "trigger": "hold", "recoveryMs": 130.0, "steps": [{ "kind": "shot" }] },
        "ammo": { "resource": { "kind": "resource", "name": "plasma" }, "costPerShot": 5 },
    }))
    .unwrap();
    let heat_desc: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 10.0,
        "range": 96.0,
        "resolution": "hitscan",
        "primary": { "trigger": "hold", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
        "heat": { "perShot": 50.0, "overheatAt": 100.0, "coolPerSecond": 50.0, "coolDelayMs": 200.0 },
    }))
    .unwrap();

    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (pawn, plasma_id, heat_id) = {
        let mut reg = registry.borrow_mut();
        reg.set_resource_vocabulary(vocab.clone());
        let pawn = reg.spawn(Transform::default());
        reg.set_component(pawn, trigger_movement()).unwrap();
        reg.mark_local_player_pawn(pawn).unwrap();
        let mut reserve = AmmoReserve::from_vocabulary(&vocab);
        reserve.settle(pawn);
        reg.set_component(pawn, reserve).unwrap();
        let plasma_id = reg.spawn(Transform::default());
        reg.set_component(plasma_id, WeaponComponent::from_descriptor(&plasma_desc))
            .unwrap();
        let heat_id = reg.spawn(Transform::default());
        reg.set_component(heat_id, WeaponComponent::from_descriptor(&heat_desc))
            .unwrap();
        let mut inv = Inventory::default();
        inv.wieldables[0] = Some(plasma_id);
        inv.wieldables[1] = Some(heat_id);
        reg.set_component(pawn, inv).unwrap();
        (pawn, plasma_id, heat_id)
    };

    let mut tick = 0_u32;
    let mut step = |fire: bool, slot: u8| {
        let mut cmd = sim_command(fire, false);
        cmd.input_tick = tick;
        tick = tick.wrapping_add(1);
        cmd.firing_slot = slot;
        run_local_only_tick(registry.clone(), plasma_id, &cmd, DT)
    };

    // Fire 20 plasma bolts (5 * 20 = 100) then verify dry-fire on the 21st pull.
    let mut shots = 0_u32;
    let mut dry_fires = 0_u32;
    for _ in 0..250 {
        let e = step(true, 0);
        for ev in &e.weapon {
            match ev.address {
                "activate" => shots += 1,
                "dry_fire" => dry_fires += 1,
                _ => {}
            }
        }
        if dry_fires > 0 {
            break;
        }
    }
    assert_eq!(shots, 20, "dev plasma rifle fires 20 shots before dry-fire");
    assert_eq!(dry_fires, 1);

    // Note: the dry-fire tick sits 8 ticks (~133 ms) after the 20th shot spent
    // the last 5 plasma (`idle_ms` is already ~133.3 ms).
    // 27 more ticks reach ~583.3 ms (< 600 ms delay): plasma stays at 0.
    for _ in 0..27 {
        tick_carrier_resources(&mut registry.borrow_mut(), DT);
    }
    assert_eq!(
        registry
            .borrow()
            .get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("plasma"),
        0
    );
    for _ in 0..250 {
        tick_carrier_resources(&mut registry.borrow_mut(), DT);
    }
    assert_eq!(
        registry
            .borrow()
            .get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("plasma"),
        100
    );

    // Heat weapon still overheats on the second shot and cools back to 0.
    let mut inv = registry
        .borrow()
        .get_component::<Inventory>(pawn)
        .unwrap()
        .clone();
    inv.active_slot = 1;
    registry.borrow_mut().set_component(pawn, inv).unwrap();
    let mut overheated = false;
    for _ in 0..20 {
        let e = step(true, 1);
        if e.weapon.iter().any(|ev| ev.address == "overheat") {
            overheated = true;
            break;
        }
    }
    assert!(overheated);
    for _ in 0..130 {
        let _ = step(false, 1);
    }
    let heat = registry
        .borrow()
        .get_component::<WeaponComponent>(heat_id)
        .unwrap()
        .heat
        .unwrap();
    assert!(!heat.overheated);
    assert_eq!(heat.heat, 0.0);
}
