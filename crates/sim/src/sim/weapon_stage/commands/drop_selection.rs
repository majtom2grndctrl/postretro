// A selection pressed on the tick its pawn drops: the touch stage, which drops,
// runs before the weapon stage, so the selection applies here first, to the
// instance the drop takes (research O5).
// See: context/lib/entity_model.md §Components (Attack modes)

use super::*;

/// Apply the local pawn's selection to its active instance ahead of this tick's
/// drop. `None` when the pawn wields no weapon. Otherwise this pre-pass owns
/// the tick's selection whatever the outcome, a refused drop or an inert
/// selection included: the caller passes the weapon stage no selector and runs
/// no second selection pass over `activation`, which would read the inputs
/// kept inert here as released and clear their latches. The inner `Some` is
/// the selection cue when a selection applied.
pub(in crate::sim) fn apply_local_selection_before_drop(
    registry: &mut EntityRegistry,
    pawn: EntityId,
    selector: weapon::mode_selection::AttackModeSelectorInput,
    activation: &mut weapon::execution::ActivationCommand,
    tick_dt: f32,
) -> Option<Option<WeaponEmission>> {
    let weapon_id = registry
        .get_component::<Inventory>(pawn)
        .ok()?
        .active_wieldable()?;
    let mut weapon_component = registry
        .get_component::<WeaponComponent>(weapon_id)
        .ok()?
        .clone();
    let may_select =
        crate::sim::player_life::permits(registry, pawn, postretro_foundation::Capability::Fire);
    let selected = weapon::mode_selection::apply_attack_mode_selection(
        &mut weapon_component,
        activation,
        selector,
        may_select,
        tick_dt,
    );
    // Written whatever the outcome: a latch released this tick clears here.
    let _ = registry.set_component(weapon_id, weapon_component);
    if selected.is_none() {
        return Some(None);
    }
    let shooter = entity_emitter(registry, pawn);
    Some(Some(weapon::mode_select_emission(
        &shooter,
        descriptor_name(registry, weapon_id),
    )))
}

/// Apply a remote owner's delivered selection to the instance its command
/// bound, ahead of this tick's drop. `true` when it applied: the caller strips
/// the press so the weapon stage never applies it twice.
pub(in crate::sim) fn apply_remote_selection_before_drop(
    registry: &mut EntityRegistry,
    remote: &RemotePawnCommand,
    tick_dt: f32,
) -> bool {
    let (Some(press), Some(weapon_id)) = (remote.command.attack_mode_press, remote.weapon) else {
        return false;
    };
    let held = registry
        .get_component::<Inventory>(remote.pawn)
        .is_ok_and(|inventory| inventory.wieldables.contains(&Some(weapon_id)));
    if !held {
        return false;
    }
    let Ok(mut weapon_component) = registry
        .get_component::<WeaponComponent>(weapon_id)
        .cloned()
    else {
        return false;
    };
    weapon::mode_selection::apply_remote_attack_mode_press(&mut weapon_component, press, tick_dt);
    let _ = registry.set_component(weapon_id, weapon_component);
    true
}
