// The expressions of an offer, read for one player as they stand now.
// See: context/lib/scripting.md §11

use postretro_entities::EntityId;
use postretro_foundation::NumberOrIr;
use postretro_foundation::ir::{
    BakedIr, CURRENT_IR_VERSION, IrNode, IrType, IrValue, bind, eval_value_checked,
};
use postretro_scripting_core::ir_player_scope::PlayerConditionScope;

use super::SettlementWorld;

/// `None` when the amount is not finite, or reads a value `player` lacks.
pub(super) fn read_amount(
    world: &SettlementWorld<'_>,
    player: EntityId,
    amount: &NumberOrIr,
) -> Option<f32> {
    let value = match amount {
        NumberOrIr::Literal(value) => *value,
        NumberOrIr::Ir(node) => match read(world, player, node, IrType::Number)? {
            IrValue::Number(value) => value,
            _ => return None,
        },
    };
    value.is_finite().then_some(value)
}

/// False too when the condition reads a value `player` lacks.
pub(super) fn read_condition(
    world: &SettlementWorld<'_>,
    player: EntityId,
    condition: &IrNode,
) -> bool {
    matches!(
        read(world, player, condition, IrType::Bool),
        Some(IrValue::Bool(true))
    )
}

fn read(
    world: &SettlementWorld<'_>,
    player: EntityId,
    node: &IrNode,
    expected: IrType,
) -> Option<IrValue> {
    let scripts = world.scripts?;
    let scope = PlayerConditionScope::with_registry(scripts.clone(), world.registry);
    scope.begin_condition();
    let baked = BakedIr {
        version: CURRENT_IR_VERSION,
        output: None,
        root: node.clone(),
    };
    let program = bind(&baked, &scope).ok()?;
    if program.root_type != expected {
        return None;
    }
    let inputs = scope.finish_condition();
    scope.seed_player(
        world.registry,
        &scripts.slot_table.borrow(),
        player,
        world.registry.seat_for_pawn(player),
    );
    if !scope.observes(&inputs) {
        return None;
    }
    eval_value_checked(&program, &scope).ok()
}
