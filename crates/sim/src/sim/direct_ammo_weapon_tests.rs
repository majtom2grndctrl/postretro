// Direct (magazineless) ammo weapons: fire from carrier count, dry-fire once
// below cost, ignore reload, share one carrier pool across weapons, and preserve
// count across drop and retake (AC 19).
// See: context/lib/items.md §1 · context/lib/entity_model.md §Components

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::WeaponDescriptor;
use postretro_entities::registry::{EntityRegistry, Transform};
use postretro_foundation::NumberOrIr;
use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};

use super::tests::{run_local_only_tick, sim_command, trigger_movement};

const DT: f32 = 1.0 / 60.0;

fn direct_plasma_weapon(cost: u32) -> WeaponComponent {
    let desc: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 10.0,
        "range": 64.0,
        "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
        "lowerMs": 0, "raiseMs": 0,
        "ammo": { "resource": { "kind": "resource", "name": "plasma" }, "costPerShot": cost },
    }))
    .unwrap();
    WeaponComponent::from_descriptor(&desc.validate().unwrap())
}

#[test]
fn magazineless_fire_dry_fire_once_ignore_reload_shared_pool_and_drop_retake_invariance() {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let vocab = Arc::new(ResourceVocabulary {
        resources: vec![ResourceDeclaration {
            name: "plasma".to_string(),
            max: NumberOrIr::Literal(12.0),
            refill: None,
        }],
    });
    let (pawn, gun_a, gun_b) = {
        let mut reg = registry.borrow_mut();
        reg.set_resource_vocabulary(vocab.clone());
        let pawn = reg.spawn(Transform::default());
        reg.set_component(pawn, trigger_movement()).unwrap();
        reg.mark_local_player_pawn(pawn).unwrap();
        let mut reserve = AmmoReserve::from_vocabulary(&vocab);
        reserve.set_exact("plasma", 12);
        reg.set_component(pawn, reserve).unwrap();
        let gun_a = reg.spawn(Transform::default());
        let gun_b = reg.spawn(Transform::default());
        reg.set_component(gun_a, direct_plasma_weapon(5)).unwrap();
        reg.set_component(gun_b, direct_plasma_weapon(5)).unwrap();
        let mut inv = Inventory::default();
        inv.wieldables[0] = Some(gun_a);
        inv.wieldables[1] = Some(gun_b);
        reg.set_component(pawn, inv).unwrap();
        (pawn, gun_a, gun_b)
    };

    let mut tick = 0_u32;
    let mut step = |fire: bool, reload: bool, slot: u8, select_slot: Option<usize>| {
        let mut cmd = sim_command(fire, reload);
        cmd.input_tick = tick;
        tick = tick.wrapping_add(1);
        cmd.firing_slot = slot;
        cmd.select_slot = select_slot;
        run_local_only_tick(registry.clone(), gun_a, &cmd, DT)
    };

    // Shot 1 on gun_a: 12 -> 7.
    let e = step(true, false, 0, None);
    assert_eq!(
        e.weapon.iter().map(|ev| ev.address).collect::<Vec<_>>(),
        vec!["activate"]
    );
    assert_eq!(
        registry
            .borrow()
            .get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("plasma"),
        7
    );

    // Reload press on direct-ammo weapon does nothing.
    let reload_events = step(false, true, 0, None);
    assert!(reload_events.weapon.is_empty());

    // Switch to gun_b sharing the same `plasma` pool: sees 7, fires -> 2.
    step(false, false, 0, Some(1));
    for _ in 0..10 {
        step(false, false, 1, None);
    }
    let e2 = step(true, false, 1, None);
    assert_eq!(
        e2.weapon.iter().map(|ev| ev.address).collect::<Vec<_>>(),
        vec!["activate"]
    );
    assert_eq!(
        registry
            .borrow()
            .get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("plasma"),
        2
    );

    // Below cost (2 < 5): dry-fires once.
    for _ in 0..10 {
        step(false, false, 1, None);
    }
    let dry = step(true, false, 1, None);
    assert_eq!(
        dry.weapon.iter().map(|ev| ev.address).collect::<Vec<_>>(),
        vec!["dry_fire"]
    );
    assert_eq!(
        registry
            .borrow()
            .get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("plasma"),
        2
    );

    // Removing and re-adding the weapon changes no carrier count.
    {
        let mut reg = registry.borrow_mut();
        let mut inv = reg.get_component::<Inventory>(pawn).unwrap().clone();
        inv.wieldables[1] = None;
        reg.set_component(pawn, inv).unwrap();
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn)
                .unwrap()
                .available("plasma"),
            2
        );
        let mut inv = reg.get_component::<Inventory>(pawn).unwrap().clone();
        inv.wieldables[1] = Some(gun_b);
        reg.set_component(pawn, inv).unwrap();
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn)
                .unwrap()
                .available("plasma"),
            2
        );
    }
}
