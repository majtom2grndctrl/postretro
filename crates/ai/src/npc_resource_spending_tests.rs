// NPC carrier resource spending: independent enemy pools, refill, magazine
// empty stop, P9 blocked-sight / rollback leaves count and refill delay
// untouched, and per-player slot defaults inside `max`/`refill` (AC 20, P9).
// See: context/lib/items.md §1 · context/lib/entity_model.md §7c

use std::sync::Arc;

use postretro_entities::ScriptCtx;
use postretro_entities::components::ammo_reserve::{AmmoReserve, settle_resources_now};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::data_descriptors::WeaponDescriptor;
use postretro_entities::registry::Transform;
use postretro_entities::slot_table::{
    NumericRange, ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_foundation::resources::{
    ResourceDeclaration, ResourceRefillDeclaration, ResourceVocabulary,
};
use postretro_foundation::{
    ActivationInput, ActivationLane, ActivationToken, IrNode, IrValue, NumberOrIr, Seat,
};
use postretro_scripting_core::resource_vocabulary::commit_resource_vocabulary;

use crate::sim::resource_parameters::{
    ResourceParameters, evaluate_resource_parameters, tick_carrier_resources,
};
use crate::weapon::FireButtonState;
use crate::weapon::execution::{
    ActivationCommand, WeaponActivationCheckpoint, advance_weapon_activation_with_reserve,
};

fn direct_weapon(cost: u32) -> WeaponComponent {
    let desc: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 10.0,
        "range": 64.0,
        "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
        "ammo": { "resource": { "kind": "resource", "name": "plasma" }, "costPerShot": cost },
    }))
    .unwrap();
    WeaponComponent::from_descriptor(&desc)
}

fn mag_weapon(mag: u32) -> WeaponComponent {
    let desc: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 10.0,
        "range": 64.0,
        "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
        "ammo": { "resource": { "kind": "resource", "name": "bullets" }, "magazine": mag, "reserve": 0 },
    }))
    .unwrap();
    WeaponComponent::from_descriptor(&desc)
}

fn fire_cmd(tick: u32) -> ActivationCommand {
    ActivationCommand {
        tick,
        pawn: 1,
        real_command: true,
        input: ActivationInput {
            initiation: Some(ActivationToken {
                start_tick: tick,
                lane: ActivationLane::Primary,
            }),
            ..Default::default()
        },
        controller_starts: false,
        primary: FireButtonState {
            pressed: true,
            active: true,
        },
        secondary: FireButtonState::default(),
        quick: FireButtonState::default(),
    }
}

#[test]
fn independent_enemy_pools_refill_mag_empty_stop_p9_blocked_sight_and_per_player_slot_defaults() {
    let ctx = ScriptCtx::new();
    // Per-owner slot with default 0; player seat raises it to 5.
    ctx.slot_table
        .borrow_mut()
        .insert(
            "skills.belt".to_string(),
            SlotRecord::new(SlotSchema {
                slot_type: SlotType::Number,
                default: Some(SlotValue::Number(0.0)),
                range: Some(NumericRange {
                    min: 0.0,
                    max: 10.0,
                }),
                persist: true,
                readonly: false,
                ownership: SlotOwnership::Mod,
                network: ReplicationScope::OwnerPrivatePlayer,
                per_owner: true,
                accumulate: None,
            }),
        )
        .unwrap();
    ctx.slot_table
        .borrow_mut()
        .get_mut("skills.belt")
        .unwrap()
        .set_per_seat_value(Seat(0), SlotValue::Number(5.0));

    let vocab = Arc::new(ResourceVocabulary {
        resources: vec![ResourceDeclaration {
            name: "plasma".to_string(),
            // Default belt=0 -> max 10 for enemies; belt=5 -> max 60 for player seat 0.
            max: NumberOrIr::Ir(IrNode::Add {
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
                    value: IrValue::Number(10.0),
                }),
            }),
            refill: Some(ResourceRefillDeclaration {
                per_second: NumberOrIr::Literal(10.0),
                delay_ms: NumberOrIr::Literal(200.0),
            }),
        }],
    });
    ctx.registry
        .borrow_mut()
        .set_resource_vocabulary(vocab.clone());
    ResourceParameters::install(&ctx);

    let (player, enemy_a, enemy_b) = {
        let mut reg = ctx.registry.borrow_mut();
        let player = reg.spawn(Transform::default());
        reg.bind_pawn_seat(player, Seat(0));
        reg.set_component(player, AmmoReserve::from_vocabulary(&vocab))
            .unwrap();
        let enemy_a = reg.spawn(Transform::default());
        let mut res_a = AmmoReserve::from_vocabulary(&vocab);
        res_a.seed_npc_direct_resources(&vocab, ["plasma"]);
        reg.set_component(enemy_a, res_a).unwrap();
        let enemy_b = reg.spawn(Transform::default());
        let mut res_b = AmmoReserve::from_vocabulary(&vocab);
        res_b.seed_npc_direct_resources(&vocab, ["plasma"]);
        reg.set_component(enemy_b, res_b).unwrap();
        evaluate_resource_parameters(&mut reg);
        (player, enemy_a, enemy_b)
    };

    // Enemies read per-player slot default (0 -> max 10); player reads seat 0 (5 -> max 60).
    {
        let reg = ctx.registry.borrow();
        assert_eq!(
            reg.get_component::<AmmoReserve>(player)
                .unwrap()
                .max_for("plasma"),
            Some(60)
        );
        assert_eq!(
            reg.get_component::<AmmoReserve>(enemy_a)
                .unwrap()
                .max_for("plasma"),
            Some(10)
        );
        assert_eq!(
            reg.get_component::<AmmoReserve>(enemy_b)
                .unwrap()
                .max_for("plasma"),
            Some(10)
        );
    }

    // Drain enemy_a independently of enemy_b and player.
    let mut gun_a = direct_weapon(6);
    {
        let mut reg = ctx.registry.borrow_mut();
        let res_a = crate::weapon_controller::actor_reserve_mut(&mut reg, enemy_a).unwrap();
        let adv = advance_weapon_activation_with_reserve(
            &mut gun_a,
            Some(res_a),
            fire_cmd(1),
            0.0,
            false,
            true,
        );
        assert!(adv.shot.is_some());
        assert_eq!(res_a.available("plasma"), 4);
        assert_eq!(
            reg.get_component::<AmmoReserve>(enemy_b)
                .unwrap()
                .available("plasma"),
            10
        );
    }

    // P9: blocked sight / rolled-back shot restores both count and refill idle timer.
    {
        let mut reg = ctx.registry.borrow_mut();
        tick_carrier_resources(&mut reg, 0.15); // idle_ms = 150 ms (< 200 ms)
        let res_a = crate::weapon_controller::actor_reserve_mut(&mut reg, enemy_a).unwrap();
        let idle_before = res_a.entry("plasma").unwrap().idle_ms();
        let checkpoint = WeaponActivationCheckpoint::capture(&gun_a, Some(res_a));
        let mut gun_rollback = gun_a.clone();
        gun_rollback.cooldown_remaining_ms = 0.0;
        res_a.spend("plasma", 4);
        assert_eq!(res_a.entry("plasma").unwrap().idle_ms(), 0.0);
        checkpoint.restore(&mut gun_rollback, Some(res_a));
        assert_eq!(res_a.available("plasma"), 4);
        assert!((res_a.entry("plasma").unwrap().idle_ms() - idle_before).abs() < 1.0e-4);
    }

    // After 100 ms + 200 ms more refill, enemy_a recovers >= 2 units and can fire again.
    {
        let mut reg = ctx.registry.borrow_mut();
        for _ in 0..30 {
            tick_carrier_resources(&mut reg, 1.0 / 60.0);
        }
        assert!(
            reg.get_component::<AmmoReserve>(enemy_a)
                .unwrap()
                .available("plasma")
                >= 6
        );
    }

    // Magazine enemy stops when its magazine empties (never refills from reserve).
    let mut mag = mag_weapon(1);
    let first =
        advance_weapon_activation_with_reserve(&mut mag, None, fire_cmd(10), 0.0, false, true);
    assert!(first.shot.is_some());
    assert_eq!(mag.magazine, 0);
    let second =
        advance_weapon_activation_with_reserve(&mut mag, None, fire_cmd(20), 200.0, false, true);
    assert!(second.shot.is_none());
    assert_eq!(mag.authorization_is_empty(&second), true);
}

trait AuthCheck {
    fn authorization_is_empty(
        &self,
        adv: &crate::weapon::execution::WeaponActivationAdvance,
    ) -> bool;
}

impl AuthCheck for WeaponComponent {
    fn authorization_is_empty(
        &self,
        adv: &crate::weapon::execution::WeaponActivationAdvance,
    ) -> bool {
        adv.authorization == Some(crate::weapon::WeaponFireAuthorization::Empty)
    }
}

/// Regression: a reload gave every enemy each resource it added, at zero, so a
/// weapon reloaded to spend one of them never fired.
#[test]
fn an_enemy_starts_full_of_an_added_resource_its_weapon_comes_to_spend() {
    let limited = |name: &str| ResourceDeclaration {
        name: name.to_string(),
        max: NumberOrIr::Literal(30.0),
        refill: None,
    };
    let ctx = ScriptCtx::new();
    let before = ResourceVocabulary {
        resources: vec![limited("shells")],
    };
    commit_resource_vocabulary(&ctx, before.clone());
    let enemy = {
        let mut reg = ctx.registry.borrow_mut();
        let enemy = reg.spawn(Transform::default());
        let mut reserve = AmmoReserve::new();
        reserve.seed_npc_direct_resources(&before, ["shells"]);
        reg.set_component(enemy, reserve).unwrap();
        settle_resources_now(&mut reg, enemy, |_| {});
        enemy
    };

    let after = ResourceVocabulary {
        resources: vec![limited("slugs"), limited("shells")],
    };
    commit_resource_vocabulary(&ctx, after.clone());
    let mut reg = ctx.registry.borrow_mut();
    settle_resources_now(&mut reg, enemy, |reserve| {
        reserve.seed_npc_direct_resources(&after, ["slugs"]);
    });
    let reserve = reg.get_component::<AmmoReserve>(enemy).unwrap();
    assert_eq!(reserve.balances().collect::<Vec<_>>(), [("slugs", 30)]);
}
