use glam::Vec3;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::{AmmoReserve, ComponentKind, EntityId, ScriptCtx, TouchMode};
use postretro_foundation::{IrNode, IrValue};

use super::*;

fn always(value: bool) -> Option<IrNode> {
    Some(IrNode::Const {
        value: IrValue::Bool(value),
    })
}

fn shells_below(limit: f32) -> Option<IrNode> {
    Some(IrNode::Lt {
        a: Box::new(IrNode::Input {
            name: "player.resource.shells".to_string(),
            owner: None,
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(limit),
        }),
    })
}

fn with_shells(ctx: &ScriptCtx, count: u32) -> EntityId {
    let mut registry = ctx.registry.borrow_mut();
    install_resource_limits(&mut registry, &[("shells", 50.0)]);
    let pawn = spawn_player_with_health(&mut registry, Vec3::ZERO, 100.0, 100.0);
    let mut reserve = AmmoReserve::default();
    reserve.set_exact("shells", count);
    registry.set_component(pawn, reserve).unwrap();
    pawn
}

fn carried(ctx: &ScriptCtx, pawn: EntityId) -> Vec<EntityId> {
    let registry = ctx.registry.borrow();
    let inventory = registry.get_component::<Inventory>(pawn).unwrap();
    inventory.wieldables.iter().flatten().copied().collect()
}

fn lies_in_world(ctx: &ScriptCtx, item: EntityId) -> bool {
    let registry = ctx.registry.borrow();
    registry
        .has_component_kind(item, ComponentKind::Touchable)
        .unwrap()
}

#[test]
fn take_when_overrides_usefulness_and_owned_copy_and_empty_item_takes_once() {
    // False refuses a useful item, true takes a useless one, and the rule
    // reads the player who would take it.
    for (take_when, held, taken) in [
        (always(false), 0, false),
        (always(true), 50, true),
        (shells_below(25.0), 30, false),
        (shells_below(25.0), 20, true),
    ] {
        let ctx = ScriptCtx::new();
        let pawn = with_shells(&ctx, held);
        let mut shells = non_weapon_descriptor(
            "shell_box",
            TouchMode::Auto,
            1.0,
            vec![resource_give("shells", 8.0)],
        );
        shells.touchable.as_mut().unwrap().take_when = take_when.clone();
        let item = spawn_give_item(&mut ctx.registry.borrow_mut(), &shells, Vec3::ZERO);

        tick_scripted(&mut TouchSystem::default(), &ctx, &[shells], &[pawn], &[]);

        assert_eq!(!lies_in_world(&ctx, item), taken, "{take_when:?} at {held}");
        let held_after = ctx
            .registry
            .borrow()
            .get_component::<AmmoReserve>(pawn)
            .unwrap()
            .available("shells");
        let expected = if taken { (held + 8).min(50) } else { held };
        assert_eq!(held_after, expected, "{take_when:?} at {held}");
    }

    // True takes a second copy of an owned weapon, but not into full slots.
    let ctx = ScriptCtx::new();
    let pawn = with_shells(&ctx, 0);
    let mut shotgun = drop_descriptor("shotgun", TouchMode::Auto, 1.0);
    shotgun.touchable.as_mut().unwrap().take_when = always(true);
    let copies: Vec<_> = (0..3)
        .map(|_| {
            spawn_item(
                &mut ctx.registry.borrow_mut(),
                "shotgun",
                Vec3::ZERO,
                TouchMode::Auto,
                8,
            )
        })
        .collect();
    {
        let mut registry = ctx.registry.borrow_mut();
        let inventory = Inventory {
            max_slots: 2,
            ..Inventory::default()
        };
        registry.set_component(pawn, inventory).unwrap();
    }
    tick_scripted(&mut TouchSystem::default(), &ctx, &[shotgun], &[pawn], &[]);
    assert_eq!(carried(&ctx, pawn), copies[..2]);
    assert!(lies_in_world(&ctx, copies[2]), "both slots are full");

    // An item that is neither a weapon nor gives anything is taken, once.
    let ctx = ScriptCtx::new();
    let pawn = with_shells(&ctx, 0);
    let key = non_weapon_descriptor("key", TouchMode::Auto, 1.0, Vec::new());
    let item = spawn_give_item(&mut ctx.registry.borrow_mut(), &key, Vec3::ZERO);
    let mut system = TouchSystem::default();
    tick_scripted(&mut system, &ctx, &[key], &[pawn], &[]);
    assert!(!lies_in_world(&ctx, item));
    assert!(
        ctx.registry
            .borrow()
            .is_marked_for_end_of_frame_removal(item)
            .unwrap()
    );
}

#[test]
fn a_press_item_prompts_only_the_players_its_rule_lets_take_it() {
    let ctx = ScriptCtx::new();
    let low = with_shells(&ctx, 10);
    let high = with_shells(&ctx, 40);
    let mut shells = non_weapon_descriptor(
        "shell_box",
        TouchMode::Press,
        1.0,
        vec![resource_give("shells", 8.0)],
    );
    shells.touchable.as_mut().unwrap().take_when = shells_below(25.0);
    let item = spawn_give_item(&mut ctx.registry.borrow_mut(), &shells, Vec3::ZERO);
    let mut system = TouchSystem::default();

    tick_scripted(&mut system, &ctx, &[shells], &[low, high], &[high]);

    assert_eq!(prompted(&system, low), Some(item));
    assert_eq!(prompted(&system, high), None);
    assert!(lies_in_world(&ctx, item), "the press came from the other");
}
