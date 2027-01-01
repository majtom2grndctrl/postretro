// `glow.byAmmo` interpolation for magazine and direct-ammo weapons on host
// simulation and connected client (AC 25).
// See: context/lib/items.md §1 · context/lib/entity_model.md §Components

use std::sync::Arc;

use postretro_entities::AmmoReserve;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};
use postretro_foundation::{NumberOrIr, UnchargedGlow};

use super::glow_test_fixtures::*;
use postretro_sim::weapon::ReplicatedWeaponProjection;

fn direct_ammo_weapon(name: &str) -> postretro_entities::EntityTypeDescriptor {
    let mut desc = weapon(
        name,
        Some(
            UnchargedGlow::ByAmmo {
                empty: level(0.0),
                full: level(1.0),
            }
            .into(),
        ),
    );
    desc.weapon.as_mut().unwrap().ammo = Some(
        serde_json::from_value(serde_json::json!({
            "resource": { "kind": "resource", "name": "plasma" },
            "costPerShot": 5
        }))
        .unwrap(),
    );
    desc
}

#[test]
fn magazine_and_direct_count_interpolation() {
    // 1. Host simulation: magazine weapon interpolates empty(0) -> half(0.5) -> full(1.0).
    let mut host = Stage::unlimited(vec![
        ammo_weapon("bolter"),
        direct_ammo_weapon("plasma_gun"),
    ]);
    let vocab = Arc::new(ResourceVocabulary {
        resources: vec![ResourceDeclaration {
            name: "plasma".to_string(),
            max: NumberOrIr::Literal(100.0),
            refill: None,
        }],
    });
    host.registry.set_resource_vocabulary(vocab.clone());
    let pawn = host.spawn_pawn();
    let bolter = host.give(pawn, 0, "bolter");
    let _plasma = host.give(pawn, 1, "plasma_gun");

    for (mag, expected) in [(20, 1.0), (10, 0.5), (0, 0.0)] {
        host.edit::<WeaponComponent>(bolter, |w| w.magazine = mag);
        host.frame();
        let shown = host.in_hand().unwrap().strength();
        assert!((shown - expected).abs() < 1.0e-5, "mag={mag}: {shown}");
    }

    // 2. Host simulation: direct-ammo weapon follows carrier count / max.
    host.edit::<postretro_entities::components::inventory::Inventory>(pawn, |inv| {
        inv.active_slot = 1
    });
    for (count, expected) in [(100, 1.0), (50, 0.5), (0, 0.0)] {
        let mut reserve = AmmoReserve::from_vocabulary(&vocab);
        reserve.set_exact("plasma", count);
        host.registry.set_component(pawn, reserve).unwrap();
        host.frame();
        let shown = host.in_hand().unwrap().strength();
        assert!((shown - expected).abs() < 1.0e-5, "plasma={count}: {shown}");
    }

    // 3. Connected client: follows projected magazine and projected direct reserve/max.
    let mut client = Stage::client(vec![
        ammo_weapon("bolter"),
        direct_ammo_weapon("plasma_gun"),
    ]);
    let cpawn = client.spawn_pawn();
    client.give(cpawn, 0, "bolter");
    client.give(cpawn, 1, "plasma_gun");

    client.host_samples(ammo_samples(0, 5.0));
    client.frame();
    assert!((client.in_hand().unwrap().strength() - 0.25).abs() < 1.0e-5);

    client.edit::<postretro_entities::components::inventory::Inventory>(cpawn, |inv| {
        inv.active_slot = 1
    });
    client.host_samples(ReplicatedWeaponProjection {
        reserve: sample(1, Some(40.0)),
        reserve_max: sample(1, Some(100.0)),
        ..Default::default()
    });
    client.frame();
    assert!((client.in_hand().unwrap().strength() - 0.4).abs() < 1.0e-5);
}
