// Carried resource limits: every growth path clamps to `max`, seed/restore/join
// warn on clamp, mid-level drops preserve excess until the next level's silent
// clamp, 16,777,216 boundary, and per-player expression `max` (P7).
// See: context/lib/items.md §1 · AC 11, AC 12

use std::sync::Arc;

use postretro_entities::ScriptCtx;
use postretro_entities::components::ammo_reserve::{
    AmmoReserve, settle_resources_now, settle_resources_on_seat_bind,
};
use postretro_entities::components::grant::{GrantOutcome, grant_resource};
use postretro_entities::registry::{EntityRegistry, Transform};
use postretro_entities::slot_table::{
    NumericRange, ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_foundation::resources::{
    DEFAULT_RESOURCE_MAX, MAX_RESOURCE_LIMIT, ResourceDeclaration, ResourceRefillDeclaration,
    ResourceVocabulary,
};
use postretro_foundation::{IrNode, IrValue, NumberOrIr, Seat};
use postretro_test_log_capture::LogCapture;

use super::resource_parameters::{
    ResourceParameters, evaluate_resource_parameters, tick_carrier_resources,
};

pub(super) fn belt_slot(default: f32) -> SlotRecord {
    SlotRecord::new(SlotSchema {
        slot_type: SlotType::Number,
        default: Some(SlotValue::Number(default)),
        range: Some(NumericRange {
            min: 0.0,
            max: 100.0,
        }),
        persist: true,
        readonly: false,
        ownership: SlotOwnership::Mod,
        network: ReplicationScope::OwnerPrivatePlayer,
        per_owner: true,
        accumulate: None,
    })
}

pub(super) fn belt_max_expr() -> NumberOrIr {
    NumberOrIr::Ir(IrNode::Add {
        a: Box::new(IrNode::Mul {
            a: Box::new(IrNode::Input {
                name: "skills.belt".to_string(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(10.0),
            }),
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(50.0),
        }),
    })
}

pub(super) fn spawn_player(ctx: &ScriptCtx) -> postretro_entities::EntityId {
    let mut reg = ctx.registry.borrow_mut();
    let pawn = reg.spawn(Transform::default());
    reg.set_component(pawn, super::tests::trigger_movement())
        .unwrap();
    let vocab = reg.resources().clone();
    reg.set_component(pawn, AmmoReserve::from_vocabulary(&vocab))
        .unwrap();
    pawn
}

fn resource_vocab() -> Arc<ResourceVocabulary> {
    Arc::new(ResourceVocabulary {
        resources: vec![
            ResourceDeclaration {
                name: "bullets".to_string(),
                max: NumberOrIr::Literal(DEFAULT_RESOURCE_MAX as f32),
                refill: None,
            },
            ResourceDeclaration {
                name: "shells".to_string(),
                max: belt_max_expr(),
                refill: None,
            },
            ResourceDeclaration {
                name: "cash".to_string(),
                max: NumberOrIr::Literal(MAX_RESOURCE_LIMIT as f32),
                refill: None,
            },
            ResourceDeclaration {
                name: "plasma".to_string(),
                max: NumberOrIr::Literal(50.0),
                refill: Some(ResourceRefillDeclaration {
                    per_second: NumberOrIr::Literal(100.0),
                    delay_ms: NumberOrIr::Literal(0.0),
                }),
            },
        ],
    })
}

fn make_ctx() -> ScriptCtx {
    let ctx = ScriptCtx::new();
    ctx.slot_table
        .borrow_mut()
        .insert("skills.belt".to_string(), belt_slot(0.0))
        .unwrap();
    ctx.registry
        .borrow_mut()
        .set_resource_vocabulary(resource_vocab());
    ResourceParameters::install(&ctx);
    ctx
}

#[test]
fn all_growth_paths_clamp_to_max_warn_on_seed_restore_join_keep_drop_until_next_level_and_p7_per_player_max()
 {
    let capture = LogCapture::start();
    let ctx = make_ctx();
    let pawn = spawn_player(&ctx);
    {
        let mut reg = ctx.registry.borrow_mut();
        reg.bind_pawn_seat(pawn, Seat(0));
    }

    // 1. Omitted/default max stops at 250.
    {
        let mut reg = ctx.registry.borrow_mut();
        assert_eq!(
            grant_resource(&mut reg, pawn, "bullets", 500.0),
            GrantOutcome::Applied
        );
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn)
                .unwrap()
                .available("bullets"),
            250
        );
        assert_eq!(
            grant_resource(&mut reg, pawn, "bullets", 1.0),
            GrantOutcome::Unchanged
        );
    }

    // 2. 16,777,215 -> 16,777,216 boundary.
    {
        let mut reg = ctx.registry.borrow_mut();
        let mut reserve = reg.get_component::<AmmoReserve>(pawn).unwrap().clone();
        reserve.set_exact("cash", MAX_RESOURCE_LIMIT - 1);
        reg.set_component(pawn, reserve).unwrap();
        assert_eq!(
            grant_resource(&mut reg, pawn, "cash", 1.0),
            GrantOutcome::Applied
        );
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn)
                .unwrap()
                .available("cash"),
            MAX_RESOURCE_LIMIT
        );
        assert_eq!(
            grant_resource(&mut reg, pawn, "cash", 1.0),
            GrantOutcome::Unchanged
        );
    }

    // 3. Refill stops at max.
    {
        let mut reg = ctx.registry.borrow_mut();
        let mut reserve = reg.get_component::<AmmoReserve>(pawn).unwrap().clone();
        reserve.spend("plasma", 10);
        reg.set_component(pawn, reserve).unwrap();
        tick_carrier_resources(&mut reg, 2.0);
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn)
                .unwrap()
                .available("plasma"),
            50
        );
    }

    // 4. Starting loadout reserve above max warns and clamps.
    {
        let mut reg = ctx.registry.borrow_mut();
        let fresh = spawn_player_raw(&mut reg);
        reg.bind_pawn_seat(fresh, Seat(1));
        let mut reserve = reg.get_component::<AmmoReserve>(fresh).unwrap().clone();
        reserve.seed_loadout_reserve("bullets", 300);
        reg.set_component(fresh, reserve).unwrap();
        settle_resources_now(&mut reg, fresh, |_| {});
        assert_eq!(
            reg.get_component::<AmmoReserve>(fresh)
                .unwrap()
                .available("bullets"),
            250
        );
        capture.assert_logged_once(log::Level::Warn, "clamped starting resource `bullets`");
    }

    // 5. P7: restore_carried with per-player belt=3 (max=80) keeps 70 without warning,
    // while warn_on_clamp=true clamps 90->80 with a warning, and next-level carry
    // (warn_on_clamp=false) clamps silently.
    ctx.slot_table
        .borrow_mut()
        .get_mut("skills.belt")
        .unwrap()
        .set_per_seat_value(Seat(2), SlotValue::Number(3.0));
    let vocab = ctx.registry.borrow().resources().clone();
    let mut carried_ok = AmmoReserve::from_vocabulary(&vocab);
    carried_ok.set_exact("shells", 70);
    let pawn_p7 = spawn_player(&ctx);
    {
        let mut reg = ctx.registry.borrow_mut();
        let mut r = reg.get_component::<AmmoReserve>(pawn_p7).unwrap().clone();
        r.restore_carried(&carried_ok, &vocab, true);
        reg.set_component(pawn_p7, r).unwrap();
        settle_resources_now(&mut reg, pawn_p7, |_| {});
        reg.bind_pawn_seat(pawn_p7, Seat(2));
        settle_resources_on_seat_bind(&mut reg, pawn_p7);
        let after = reg.get_component::<AmmoReserve>(pawn_p7).unwrap();
        assert_eq!(after.max_for("shells"), Some(80));
        assert_eq!(after.available("shells"), 70);
    }
    capture.assert_not_logged(
        log::Level::Warn,
        "clamped carried resource `shells` from 70",
    );

    let mut carried_high = AmmoReserve::from_vocabulary(&vocab);
    carried_high.set_exact("shells", 95);
    let pawn_warn = spawn_player(&ctx);
    {
        let mut reg = ctx.registry.borrow_mut();
        reg.bind_pawn_seat(pawn_warn, Seat(2));
        let mut r = reg.get_component::<AmmoReserve>(pawn_warn).unwrap().clone();
        r.restore_carried(&carried_high, &vocab, true);
        reg.set_component(pawn_warn, r).unwrap();
        settle_resources_now(&mut reg, pawn_warn, |_| {});
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn_warn)
                .unwrap()
                .available("shells"),
            80
        );
    }
    capture.assert_logged_once(
        log::Level::Warn,
        "clamped carried resource `shells` from 95 to its maximum 80",
    );

    // Next-level carry (warn_on_clamp=false) drops excess silently.
    let pawn_next = spawn_player(&ctx);
    {
        let mut reg = ctx.registry.borrow_mut();
        reg.bind_pawn_seat(pawn_next, Seat(2));
        let mut r = reg.get_component::<AmmoReserve>(pawn_next).unwrap().clone();
        r.restore_carried(&carried_high, &vocab, false);
        reg.set_component(pawn_next, r).unwrap();
        settle_resources_now(&mut reg, pawn_next, |_| {});
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn_next)
                .unwrap()
                .available("shells"),
            80
        );
    }
    let warn_count = capture
        .records()
        .iter()
        .filter(|r| {
            r.message
                .contains("clamped carried resource `shells` from 95")
        })
        .count();
    assert_eq!(warn_count, 1, "level change clamp must not warn");
}

fn spawn_player_raw(reg: &mut EntityRegistry) -> postretro_entities::EntityId {
    let pawn = reg.spawn(Transform::default());
    let vocab = reg.resources().clone();
    reg.set_component(pawn, AmmoReserve::from_vocabulary(&vocab))
        .unwrap();
    pawn
}

#[test]
fn falling_max_keeps_excess_blocks_grants_and_refill_and_rising_max_adds_nothing() {
    let ctx = make_ctx();
    ctx.slot_table
        .borrow_mut()
        .get_mut("skills.belt")
        .unwrap()
        .set_per_seat_value(Seat(0), SlotValue::Number(3.0));
    let pawn = spawn_player(&ctx);
    {
        let mut reg = ctx.registry.borrow_mut();
        reg.bind_pawn_seat(pawn, Seat(0));
        reg.advance_host_tick();
        evaluate_resource_parameters(&mut reg);
        let mut r = reg.get_component::<AmmoReserve>(pawn).unwrap().clone();
        r.set_exact("shells", 75);
        reg.set_component(pawn, r).unwrap();
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn)
                .unwrap()
                .max_for("shells"),
            Some(80)
        );
    }

    // Drop belt to 0 -> max drops 80 -> 50, count stays 75, grants refused.
    ctx.slot_table
        .borrow_mut()
        .get_mut("skills.belt")
        .unwrap()
        .set_per_seat_value(Seat(0), SlotValue::Number(0.0));
    {
        let mut reg = ctx.registry.borrow_mut();
        reg.advance_host_tick();
        evaluate_resource_parameters(&mut reg);
        let r = reg.get_component::<AmmoReserve>(pawn).unwrap();
        assert_eq!(r.max_for("shells"), Some(50));
        assert_eq!(r.available("shells"), 75);
        assert_eq!(
            grant_resource(&mut reg, pawn, "shells", 5.0),
            GrantOutcome::Unchanged
        );
        assert_eq!(
            reg.get_component::<AmmoReserve>(pawn)
                .unwrap()
                .available("shells"),
            75
        );
    }

    // Rise belt to 5 -> max rises 50 -> 100, count stays 75 (adds nothing).
    ctx.slot_table
        .borrow_mut()
        .get_mut("skills.belt")
        .unwrap()
        .set_per_seat_value(Seat(0), SlotValue::Number(5.0));
    {
        let mut reg = ctx.registry.borrow_mut();
        reg.advance_host_tick();
        evaluate_resource_parameters(&mut reg);
        let r = reg.get_component::<AmmoReserve>(pawn).unwrap();
        assert_eq!(r.max_for("shells"), Some(100));
        assert_eq!(r.available("shells"), 75);
    }
}

// Production change this catches: a limit step that visits what a level holds
// still.
#[test]
fn a_held_enemys_limits_evaluate_once_the_level_is_let_go() {
    let ctx = make_ctx();
    let mut reg = ctx.registry.borrow_mut();
    let enemy = reg.spawn(Transform::default());
    let vocab = reg.resources().clone();
    reg.set_component(enemy, AmmoReserve::from_vocabulary(&vocab))
        .unwrap();
    let max = |reg: &EntityRegistry| {
        let resources = reg.get_component::<AmmoReserve>(enemy).unwrap();
        resources.max_for("shells")
    };
    reg.hold_level();
    reg.advance_host_tick();
    evaluate_resource_parameters(&mut reg);
    assert_eq!(max(&reg), Some(DEFAULT_RESOURCE_MAX));

    reg.release_level_hold();
    reg.advance_host_tick();
    evaluate_resource_parameters(&mut reg);
    assert_eq!(max(&reg), Some(50), "ten a belt and fifty, with no belt");
}
