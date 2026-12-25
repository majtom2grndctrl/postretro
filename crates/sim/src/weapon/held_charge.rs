// How far a held shot has charged, the one rule the HUD and a weapon's glow
// share, and when a held charge stops showing.
// See: context/lib/entity_model.md §Components · context/lib/ui.md

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::ActivationToken;

/// The activation `weapon` is charging and its fraction of a full charge, by
/// the installed lane's fixed-tick cursor: rendered frames between ticks cannot
/// advance it. `None` while nothing is held. The fraction of a lane that needs
/// no ticks to charge is not a number.
pub fn held_charge(weapon: &WeaponComponent) -> Option<(ActivationToken, f32)> {
    let WieldableState::Charging(cursor) = weapon.state else {
        return None;
    };
    let timing = crate::weapon::execution::action_program(weapon, cursor.mode, cursor.token.lane)?
        .timing
        .charge?;
    let fixed_tick = cursor.last_advanced_tick.unwrap_or(cursor.accepted_tick);
    let elapsed_ticks = fixed_tick.wrapping_sub(cursor.accepted_tick);
    Some((
        cursor.token,
        elapsed_ticks.min(timing.full_ticks) as f32 / timing.full_ticks as f32,
    ))
}

/// [`held_charge`] of the weapon `pawn` wields. Switching away or dying clears
/// it before the simulation has had a tick to cancel the component.
pub fn pawn_held_charge(
    registry: &EntityRegistry,
    pawn: EntityId,
    inventory: &Inventory,
    weapon: &WeaponComponent,
) -> Option<(ActivationToken, f32)> {
    if inventory.switch_target.is_some()
        || crate::scripting_systems::health::is_terminally_committed_to_removal(registry, pawn)
        || !crate::weapon::pawn_gate::pawn_can_fire(registry, pawn)
    {
        return None;
    }
    held_charge(weapon)
}

/// Whether the local player's input has already ended the activation `token` on
/// `weapon`, which `suppression` names, while its component still charges.
pub fn is_suppressed(
    suppression: Option<(EntityId, ActivationToken)>,
    weapon: EntityId,
    token: ActivationToken,
) -> bool {
    suppression == Some((weapon, token))
}
