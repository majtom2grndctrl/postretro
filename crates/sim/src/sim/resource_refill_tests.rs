// Resource refill timing: delay, rate, cap, holstered/dropped/unheld pools,
// and spend vs take delay-reset rules (AC 17, P10, P32).
// See: context/lib/items.md §1

use std::sync::Arc;

use postretro_entities::ScriptCtx;
use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_entities::components::grant::{GrantOutcome, grant_resource, take_resource};
use postretro_entities::registry::{EntityRegistry, Transform};
use postretro_foundation::resources::{
    ResourceDeclaration, ResourceRefillDeclaration, ResourceVocabulary,
};
use postretro_foundation::{IrNode, IrValue, NumberOrIr};
use postretro_test_log_capture::LogCapture;

use super::resource_parameters::{
    ResourceParameters, evaluate_resource_parameters, tick_carrier_resources,
};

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

/// Regression: a count brought in from a save or the last level refilled at once
/// under a literal delay, and waited the delay out first under an expression.
#[test]
fn a_carried_count_refills_at_once_whether_its_delay_is_a_literal_or_an_expression() {
    let charge = |name: &str, delay_ms| ResourceDeclaration {
        name: name.to_string(),
        max: NumberOrIr::Literal(100.0),
        refill: Some(ResourceRefillDeclaration {
            per_second: NumberOrIr::Literal(60.0),
            delay_ms,
        }),
    };
    let expression = NumberOrIr::Ir(IrNode::Const {
        value: IrValue::Number(600.0),
    });
    let ctx = ScriptCtx::new();
    let vocab = Arc::new(ResourceVocabulary {
        resources: vec![
            charge("literal", NumberOrIr::Literal(600.0)),
            charge("expression", expression),
        ],
    });
    ctx.registry
        .borrow_mut()
        .set_resource_vocabulary(vocab.clone());
    ResourceParameters::install(&ctx);

    let mut reg = ctx.registry.borrow_mut();
    let pawn = reg.spawn(Transform::default());
    let mut carried = AmmoReserve::new();
    for name in ["literal", "expression"] {
        carried.set_exact(name, 5);
    }
    let mut reserve = AmmoReserve::new();
    reserve.restore_carried(&carried, &vocab, false);
    reg.set_component(pawn, reserve).unwrap();
    let held = |reg: &EntityRegistry| {
        let reserve = reg.get_component::<AmmoReserve>(pawn).unwrap();
        ["literal", "expression"].map(|name| reserve.available(name))
    };

    evaluate_resource_parameters(&mut reg);
    tick_carrier_resources(&mut reg, 0.1);
    assert_eq!(held(&reg), [11, 11]);

    // What the carrier spends, both wait for.
    let mut reserve = reg.get_component::<AmmoReserve>(pawn).unwrap().clone();
    for name in ["literal", "expression"] {
        reserve.spend(name, 11);
    }
    reg.set_component(pawn, reserve).unwrap();
    tick_carrier_resources(&mut reg, 0.5);
    assert_eq!(held(&reg), [0, 0]);
    tick_carrier_resources(&mut reg, 0.1);
    assert_eq!(held(&reg), [6, 6]);
}

/// Regression: the fault warning said a value was missing and never which.
#[test]
fn a_fault_names_the_slot_that_has_no_value() {
    let ctx = ScriptCtx::new();
    let vocab = Arc::new(ResourceVocabulary {
        resources: vec![ResourceDeclaration {
            name: "plasma".to_string(),
            max: NumberOrIr::Ir(IrNode::Input {
                name: "occupancy.shop.occupants".to_string(),
                owner: None,
            }),
            refill: None,
        }],
    });
    ctx.registry
        .borrow_mut()
        .set_resource_vocabulary(vocab.clone());
    ResourceParameters::install(&ctx);
    let mut reg = ctx.registry.borrow_mut();
    let pawn = reg.spawn(Transform::default());
    reg.set_component(pawn, AmmoReserve::from_vocabulary(&vocab))
        .unwrap();

    let capture = LogCapture::start();
    for _ in 0..3 {
        evaluate_resource_parameters(&mut reg);
    }
    capture.assert_logged_once(
        log::Level::Warn,
        "faulted: slot `occupancy.shop.occupants` has no value",
    );
}
