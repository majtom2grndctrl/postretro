// `attackMode.is(mode)` binding shared by player-event and local store scopes.
// See: context/lib/scripting.md §11 (IR substrate), §12 (Player events)

// The leaf names a mode; bind resolves it once to the mode's game-wide
// interned number, failing for a mode no installed weapon lists. A player-event
// condition compares that number with the evaluated player's per-player
// `player.attackMode`; a local read compares the name with this machine's own
// `player.weapon.mode` fact, the owner's prediction.

use crate::ctx::ScriptCtx;

pub(crate) const ATTACK_MODE_INPUT_PREFIX: &str = "player.inAttackMode:";

/// The local fact a store-scope read compares the name against.
pub(crate) const LOCAL_ATTACK_MODE_SLOT: &str = "player.weapon.mode";

/// The interned number of `name` when an installed weapon lists it, at bind.
pub(crate) fn resolve_attack_mode_number(ctx: &ScriptCtx, name: &str) -> Option<u32> {
    let number = ctx.data_registry.borrow().listed_attack_mode_number(name);
    if number.is_none() {
        log::error!("[Scripting] cannot bind attackMode.is: no weapon lists attack mode `{name}`");
    }
    number
}

#[cfg(test)]
#[path = "attack_mode_inputs_tests.rs"]
mod tests;
