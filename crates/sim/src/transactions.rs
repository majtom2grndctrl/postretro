//! A player asks for a transaction. Every route of buying one comes through
//! here, on the host alone.
//! See: context/lib/items.md §4

use postretro_entities::{EntityId, EntityRegistry, SaleAttempt, SaleOf, ScriptCtx};
use postretro_foundation::AuthoredHandle;
use postretro_foundation::transactions::TransactionVocabulary;
use postretro_scripting_core::group_resolution::{
    extend_with_player_pawns, group_commands_apply_here,
};
use postretro_scripting_core::reaction_registry::{ReactionError, ReactionPrimitiveRegistry};
use postretro_scripting_core::sequence::{SequenceError, SequencedPrimitiveRegistry};

use crate::sim::player_life::may_deal;
use crate::sim::settlement::{Accept, Lot, Offer, SettlementWorld, settle};

pub(crate) const TRANSACT: &str = "transact";

/// The player of `pawn` asks for the transaction `name`: they pay and it gives
/// all it lists, or nothing changes. A player event reports either. The name is
/// looked up now, so a hot reload's transactions are the ones on sale. Nothing
/// is for sale in a level behind the frontend menu.
///
/// The caller holds no borrow of the slot table or of the sales.
pub fn transact(registry: &mut EntityRegistry, ctx: &ScriptCtx, pawn: EntityId, name: &str) {
    if !group_commands_apply_here(ctx) || registry.is_backdrop() {
        return;
    }
    let mut players = Vec::new();
    extend_with_player_pawns(registry, None, &mut players);
    if !players.contains(&pawn) {
        log::warn!("[Settlement] `{name}`: {pawn:?} is not a live player pawn; nothing is sold");
        return;
    }
    if ctx.sales.borrow_mut().puts_off(pawn, name) {
        return;
    }
    let sold = sell(registry, ctx, &players, pawn, name);
    ctx.sales.borrow_mut().record(SaleAttempt {
        pawn,
        of: SaleOf::Transaction(name.to_string()),
        sold,
    });
}

/// Whether it went through.
fn sell(
    registry: &mut EntityRegistry,
    ctx: &ScriptCtx,
    players: &[EntityId],
    payer: EntityId,
    name: &str,
) -> bool {
    let data = ctx.data_registry.borrow();
    let mut sales = ctx.sales.borrow_mut();
    let Some(transaction) = data.transactions.get(name) else {
        sales.warnings.unknown_transaction(name);
        return false;
    };
    if !may_deal(registry, payer) {
        return false;
    }
    let offer = Offer {
        name,
        when: transaction.when.as_ref(),
        accept: Accept::WhenItHelps,
        cost: &transaction.cost,
        lot: Lot::Listed(&transaction.gives),
        credits: transaction.credits,
        payer,
        players,
    };
    let mut world = SettlementWorld {
        registry,
        descriptors: &data.entities,
        scripts: Some(ctx),
        warnings: &mut sales.warnings,
    };
    let Ok(settled) = settle(&mut world, &offer) else {
        return false;
    };
    sales.arm(settled.armed);
    true
}

/// The transaction a `transact` step names.
pub(crate) fn transaction_name(args: &serde_json::Value) -> Result<String, String> {
    let handle = AuthoredHandle(args.get("transaction").cloned().unwrap_or_default());
    let handle = handle.handle("transact.transaction")?;
    handle.expect_transaction().map(str::to_string)
}

/// Check a `transact` step against the registered transactions. Any other step
/// passes.
pub fn validate_transaction_reference_args(
    primitive: &str,
    args: &serde_json::Value,
    vocabulary: &TransactionVocabulary,
) -> Result<(), String> {
    if primitive != TRANSACT {
        return Ok(());
    }
    vocabulary.check_name("transact.transaction", &transaction_name(args)?)
}

/// `transact` at the end of a frame, for a step that names a tag or an entity.
/// One on `on.player` or `on.activators` sells within its tick and is dropped
/// here: a reaction that another one fires has neither.
pub fn register_transaction_reaction_primitives(
    registry: &mut ReactionPrimitiveRegistry,
    ctx: ScriptCtx,
) {
    registry.register(TRANSACT, move |registry, targets, args| {
        let name =
            transaction_name(args).map_err(|reason| ReactionError::InvalidArgument { reason })?;
        for &pawn in targets {
            transact(registry, &ctx, pawn, &name);
        }
        Ok(())
    });
}

/// As [`register_transaction_reaction_primitives`], for a step of a sequence.
pub fn register_sequenced_transaction_primitives(
    registry: &mut SequencedPrimitiveRegistry,
    ctx: ScriptCtx,
) {
    registry.register(TRANSACT, move |pawn, args| {
        let name =
            transaction_name(args).map_err(|reason| SequenceError::InvalidArgument { reason })?;
        transact(&mut ctx.registry.borrow_mut(), &ctx, pawn, &name);
        Ok(())
    });
}
