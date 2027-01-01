// Resource refill timing: delay, rate, cap, holstered/dropped/unheld pools,
// and spend vs take delay-reset rules (AC 17, P10, P32).
// See: context/lib/items.md §1

use std::sync::Arc;

use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_entities::components::grant::{GrantOutcome, grant_resource, take_resource};
use postretro_entities::registry::{EntityRegistry, Transform};
use postretro_foundation::NumberOrIr;
use postretro_foundation::resources::{
    ResourceDeclaration, ResourceRefillDeclaration, ResourceVocabulary,
};

use super::resource_parameters::tick_carrier_resources;

#[test]
fn delay_rate_cap_holstered_dropped_unheld_and_spend_vs_take_reset_rules() {
    let vocab = Arc::new(ResourceVocabulary {
        resources: vec![
            ResourceDeclaration {
                name: "plasma".to_string(),
                max: NumberOrIr::Literal(100.0),
                refill: Some(ResourceRefillDeclaration {
                    per_second: NumberOrIr::Literal(25.0),
                    delay_ms: NumberOrIr::Literal(600.0),
                }),
            },
            ResourceDeclaration {
                name: "trickle".to_string(),
                max: NumberOrIr::Literal(10.0),
                refill: Some(ResourceRefillDeclaration {
                    per_second: NumberOrIr::Literal(1.0),
                    delay_ms: NumberOrIr::Literal(0.0),
                }),
            },
        ],
    });
    let mut reg = EntityRegistry::new();
    reg.set_resource_vocabulary(vocab.clone());
    // Pawn with NO inventory / weapon held still refills (unheld / dropped / holstered).
    let pawn = reg.spawn(Transform::default());
    let mut reserve = AmmoReserve::from_vocabulary(&vocab);
    reserve.settle(pawn);
    assert_eq!(reserve.available("plasma"), 100);
    assert_eq!(reserve.spend("plasma", 100), 100);
    assert_eq!(reserve.spend("trickle", 10), 10);
    reg.set_component(pawn, reserve).unwrap();

    let dt = 1.0_f32 / 60.0;
    // 35 ticks = 583.3 ms (< 600 ms): plasma stays at 0.
    for _ in 0..35 {
        tick_carrier_resources(&mut reg, dt);
    }
    assert_eq!(
        reg.get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("plasma"),
        0
    );

    // 61 more ticks reach 1600 ms (600 ms delay + 1.0 s refill): plasma = 25.
    for _ in 0..61 {
        tick_carrier_resources(&mut reg, dt);
    }
    assert_eq!(
        reg.get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("plasma"),
        25
    );
    assert_eq!(
        reg.get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("trickle"),
        1
    );

    // A grant does NOT restart the delay; `take_resource` does NOT restart it (P10).
    let idle_before = reg
        .get_component::<AmmoReserve>(pawn)
        .unwrap()
        .entry("plasma")
        .unwrap()
        .idle_ms();
    assert_eq!(
        grant_resource(&mut reg, pawn, "plasma", 5.0),
        GrantOutcome::Applied
    );
    assert_eq!(
        take_resource(&mut reg, pawn, "plasma", 5.0),
        GrantOutcome::Applied
    );
    assert!(
        (reg.get_component::<AmmoReserve>(pawn)
            .unwrap()
            .entry("plasma")
            .unwrap()
            .idle_ms()
            - idle_before)
            .abs()
            < 1.0e-4
    );

    // A zero-unit spend (refused purchase / no-op cost) does NOT restart delay (P32).
    {
        let mut r = reg.get_component::<AmmoReserve>(pawn).unwrap().clone();
        assert_eq!(r.spend("plasma", 0), 0);
        reg.set_component(pawn, r).unwrap();
    }
    assert!(
        (reg.get_component::<AmmoReserve>(pawn)
            .unwrap()
            .entry("plasma")
            .unwrap()
            .idle_ms()
            - idle_before)
            .abs()
            < 1.0e-4
    );

    // A positive spend during refill DOES restart the delay.
    {
        let mut r = reg.get_component::<AmmoReserve>(pawn).unwrap().clone();
        assert_eq!(r.spend("plasma", 5), 5);
        assert_eq!(r.entry("plasma").unwrap().idle_ms(), 0.0);
        reg.set_component(pawn, r).unwrap();
    }
    for _ in 0..30 {
        tick_carrier_resources(&mut reg, dt);
    }
    assert_eq!(
        reg.get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("plasma"),
        20,
        "shot during refill restarted 600 ms delay"
    );

    // Long refill caps cleanly at 100.
    for _ in 0..400 {
        tick_carrier_resources(&mut reg, dt);
    }
    assert_eq!(
        reg.get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("plasma"),
        100
    );
}
