//! Two sales in one tick: what the first does to a limit, the second reads.

use postretro_foundation::ir::{IrValue, bind_value, eval_value};
use postretro_scripting_core::ir_scopes::DispatchScope;

use super::*;
use crate::sim::resource_parameters::evaluate_resource_parameters;

fn minus(a: IrNode, b: IrNode) -> IrNode {
    add(a, mul(b, constant(-1.0)))
}

/// As many shells as there is room for.
fn missing_shells() -> NumberOrIr {
    expr(minus(
        input("player.resource.shells.max"),
        input("player.resource.shells"),
    ))
}

/// Regression: a sale read the limits the tick began with, so a fill bought after
/// a belt the same tick was refused, and one bought after selling the belt was
/// charged for shells that no longer fitted.
#[test]
fn a_fill_is_priced_by_the_belt_as_the_sale_before_it_left_it() {
    let belt = [slot("skills.belt", lit(1.0))];
    let fill = [resource("shells", missing_shells())];
    let a_cash_each = [resource("cash", missing_shells())];

    let mut shop = Shop::with_players(1);
    shop.hold(0, "shells", 50);
    shop.hold(0, "cash", 100);
    assert!(shop.sell(0, &Sale::of(&[], &belt)).is_ok());
    assert!(shop.sell(0, &Sale::of(&a_cash_each, &fill)).is_ok());
    let held = shop.holdings(0);
    assert_eq!((held.shells, held.cash), (60, 90));

    let mut shop = Shop::with_players(1);
    shop.set_slot(0, "skills.belt", 1.0);
    evaluate_resource_parameters(&mut shop.ctx.registry.borrow_mut());
    shop.hold(0, "shells", 40);
    shop.hold(0, "cash", 100);
    assert!(shop.sell(0, &Sale::of(&belt, &[cash(5.0)])).is_ok());
    assert!(shop.sell(0, &Sale::of(&a_cash_each, &fill)).is_ok());
    let held = shop.holdings(0);
    assert_eq!((held.shells, held.cash), (50, 95));
}

/// Regression: as the belt's, for every other limit an expression can move.
#[test]
fn health_armor_and_weapon_slots_are_read_as_the_sale_before_left_them() {
    let mut shop = Shop::with_players(1);
    let capacity = add(constant(100.0), mul(input("skills.vigor"), constant(50.0)));
    {
        let mut data = shop.ctx.data_registry.borrow_mut();
        let body = data.entities[0].health.as_mut().unwrap();
        body.layers[0].capacity = expr(capacity);
    }
    DefenseParameters::install(&shop.ctx);
    let both = [weapon("rifle"), weapon("launcher")];
    assert!(shop.sell(0, &Sale::of(&[], &both)).is_ok());

    let upgrades = [
        slot("skills.vigor", lit(1.0)),
        slot("skills.pockets", lit(1.0)),
    ];
    assert!(shop.sell(0, &Sale::of(&[], &upgrades)).is_ok());

    let missing = |max, held| expr(minus(input(max), input(held)));
    let refit = [
        GiveDescriptor::Health {
            amount: missing("player.maxHealth", "player.health"),
        },
        GiveDescriptor::Layer {
            layer: AuthoredHandle::from_handle(&HandleRef::DefenseLayer {
                name: "shield".to_string(),
            }),
            amount: missing("player.defense.shield.capacity", "player.defense.shield"),
        },
    ];
    assert!(shop.sell(0, &Sale::of(&[], &refit)).is_ok());
    let held = shop.holdings(0);
    assert_eq!((held.health, held.armor), (125.0, 150.0));

    let has_room = IrNode::Gt {
        a: Box::new(input("player.weaponSlots.max")),
        b: Box::new(input("player.weaponSlots.current")),
    };
    let gun = [weapon("shotgun")];
    let guarded = || Sale {
        when: Some(has_room.clone()),
        ..Sale::of(&[], &gun)
    };
    assert!(shop.sell(0, &guarded()).is_ok());
    assert_eq!(shop.sell(0, &guarded()), Err(Refusal::Condition));
}

/// Regression: a reaction to a sale read the limits the tick began with, so a
/// refill it granted after a belt gave nothing.
#[test]
fn a_reaction_reads_every_limit_as_the_sale_it_answers_left_it() {
    let mut shop = Shop::with_players(1);
    let capacity = add(constant(100.0), mul(input("skills.vigor"), constant(50.0)));
    {
        let mut data = shop.ctx.data_registry.borrow_mut();
        let body = data.entities[0].health.as_mut().unwrap();
        body.layers[0].capacity = expr(capacity);
    }
    DefenseParameters::install(&shop.ctx);
    let upgrades = ["skills.belt", "skills.vigor", "skills.pockets"].map(|by| slot(by, lit(1.0)));
    assert!(shop.sell(0, &Sale::of(&[], &upgrades)).is_ok());

    let mut scope = DispatchScope::player_event(shop.ctx.clone(), &[]);
    let limits = [
        "player.resource.shells.max",
        "player.maxHealth",
        "player.defense.shield.capacity",
        "player.weaponSlots.max",
    ]
    .map(|name| {
        let read = IrNode::Input {
            name: name.to_string(),
            owner: Some("@player".to_string()),
        };
        bind_value(&read, &scope).unwrap()
    });
    scope.seed_event_player(&shop.ctx.registry.borrow(), Some(shop.players[0]));
    let read = limits.map(|limit| eval_value(&limit, &scope));
    assert_eq!(read, [60.0, 125.0, 150.0, 3.0].map(IrValue::Number));
}

/// `sell` checks that the preview leaves the player without the entry.
#[test]
fn a_player_without_a_resource_is_sold_it() {
    let mut shop = Shop::with_players(1);
    let mut empty = AmmoReserve::new();
    empty.set_exact("cash", 10);
    let pawn = shop.players[0];
    shop.ctx
        .registry
        .borrow_mut()
        .set_component(pawn, empty)
        .unwrap();
    assert!(
        shop.sell(0, &Sale::of(&[cash(10.0)], &[shells(60.0)]))
            .is_ok()
    );
    let held = shop.holdings(0);
    assert_eq!((held.shells, held.cash), (50, 0));
}
