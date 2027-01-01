// A pawn's quick-melee weapon on one host tick: decide and advance it before the
// weapon in hand, whatever that hand holds.
// See: context/lib/entity_model.md §Components (Weapon activations)

use super::shot::{ResolvedTick, ShotScene, ShotWeapon, resolve_weapon_tick};
use super::*;
use crate::sim::RemoteQuickMelee;
use crate::weapon::StartPermission;
use crate::weapon::execution::ActivationCommand;
use crate::weapon::quick_melee::{
    HandTick, QuickMeleeAdvance, QuickMeleeTick, advance_quick_melee, cut_hand, hand_permission,
    quick_in_play, rest_quick_melee,
};
use postretro_entities::components::inventory::QUICK_MELEE_SLOT;
use postretro_entities::{ComponentKind, ComponentValue};

/// Run the part of `command` that reaches the quick weapon for the hand, and rest the
/// pawn's others, all in the registry. `None` when none is for this hand; no resolved
/// tick when it swung nothing.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_local_quick_melee(
    registry: &mut EntityRegistry,
    pawn: Option<EntityId>,
    inventory: Option<&Inventory>,
    hand: Option<&mut WeaponComponent>,
    mut command: ActivationCommand,
    tick: QuickMeleeTick,
    tick_dt: f32,
    scene: ShotScene<'_>,
) -> Option<(HandTick, Option<ResolvedTick>)> {
    let inventory = inventory?;
    let dt_ms = tick_dt.max(0.0) * 1000.0;
    let in_play = quick_in_play(registry, inventory);
    let quick = in_play.map(|quick| quick.weapon);
    rest_quick_melee(registry, inventory, quick, &command, tick, dt_ms, false);
    let in_play = in_play?;
    let quick = in_play.weapon;
    let permission = if in_play.selected {
        hand_permission(hand.as_deref(), tick)
    } else {
        StartPermission::Refused
    };
    // In place: most ticks swing nothing, and a copy allocates.
    let Ok((component, carrier_reserve)) = registry.weapon_and_carrier_reserve_mut(quick, pawn)
    else {
        return None;
    };
    let mut advance = advance_quick_melee(
        component,
        carrier_reserve,
        permission,
        &mut command,
        tick,
        dt_ms,
        false,
    );
    if advance.activation.initiated.is_some() {
        advance.hand.cut = hand.and_then(|hand| cut_hand(hand, tick.hand_timer_ends));
    }
    let swung =
        advance.activation.authorization.is_some() || advance.activation.open_strike.is_some();
    let swinging = swung.then(|| component.clone());
    let resolved = swinging.map(|mut component| {
        let resolved = resolve_weapon_tick(
            registry,
            pawn,
            // A strike leaves the body: no pellets to salt and no muzzle.
            ShotWeapon {
                entity: quick,
                slot: QUICK_MELEE_SLOT,
                pellet_salt_name: "",
                placement: &WeaponPlacementDescriptor::default(),
            },
            &mut component,
            &mut advance.activation,
            scene,
        );
        let _ = registry.set_component(quick, component);
        resolved
    });
    Some((advance.hand, resolved))
}

/// Count down the recovery of every quick weapon of a remote pawn but `quick`, the one
/// its command reaches.
pub(super) fn rest_other_remote_quick_melee(
    registry: &mut EntityRegistry,
    remote: &RemotePawnCommand,
    command: &ActivationCommand,
    tick_dt: f32,
) {
    let Ok(inventory) = registry.get_component::<Inventory>(remote.pawn).cloned() else {
        return;
    };
    let in_play = remote.quick.as_ref().map(|quick| quick.weapon);
    let tick = QuickMeleeTick {
        alive: crate::weapon::pawn_gate::pawn_can_fire(registry, remote.pawn),
        vaulting: false,
        aimed: false,
        block_during_reload: false,
        hand_timer_ends: false,
        hand_lowers: false,
    };
    let dt_ms = tick_dt.max(0.0) * 1000.0;
    rest_quick_melee(registry, &inventory, in_play, command, tick, dt_ms, false);
}

/// Advance a remote pawn's quick weapon in place when it runs nothing and its
/// command asks nothing of it, as on most ticks. `false`: it needs its whole part of
/// the weapon stage.
pub(super) fn rest_remote_quick_melee(
    registry: &mut EntityRegistry,
    remote: &RemotePawnCommand,
    quick: &RemoteQuickMelee,
    mut command: ActivationCommand,
    tick_dt: f32,
) -> bool {
    let input = command.input;
    if input.initiation.is_some()
        || input.release.is_some()
        || input.cancel.is_some()
        || quick.rejected_activation.is_some()
        || !registry
            .get_component::<Inventory>(remote.pawn)
            .is_ok_and(|inventory| inventory.quick_weapons().any(|it| it == quick.weapon))
    {
        return false;
    }
    let tick = QuickMeleeTick {
        alive: crate::weapon::pawn_gate::pawn_can_fire(registry, remote.pawn),
        vaulting: false,
        aimed: false,
        block_during_reload: false,
        hand_timer_ends: false,
        hand_lowers: remote.equip.begin_lower_after_machine.is_some(),
    };
    let Ok(ComponentValue::Weapon(component)) =
        registry.get_component_value_mut(quick.weapon, ComponentKind::Weapon)
    else {
        return false;
    };
    if component.state.activation_cursor().is_some() {
        return false;
    }
    advance_quick_melee(
        component,
        None,
        StartPermission::Refused,
        &mut command,
        tick,
        tick_dt.max(0.0) * 1000.0,
        false,
    );
    true
}

/// Advance a remote pawn's quick weapon. Its host is the authority on what the
/// hand allows, so every wieldable is asked, whichever slot the client names.
pub(super) fn advance_remote_quick_melee(
    registry: &mut EntityRegistry,
    remote: &RemotePawnCommand,
    component: &mut WeaponComponent,
    mut command: ActivationCommand,
    tick: QuickMeleeTick,
    tick_dt: f32,
) -> QuickMeleeAdvance {
    let timer_ends =
        |weapon: &WeaponComponent| crate::sim::reload::timer_expires_this_tick(weapon, tick_dt);
    let permission = registry
        .get_component::<Inventory>(remote.pawn)
        .ok()
        .into_iter()
        .flat_map(|inventory| inventory.wieldables.iter().flatten())
        .filter_map(|&weapon| registry.get_component::<WeaponComponent>(weapon).ok())
        .map(|weapon| {
            let tick = QuickMeleeTick {
                hand_timer_ends: timer_ends(weapon),
                ..tick
            };
            hand_permission(Some(weapon), tick)
        })
        .fold(hand_permission(None, tick), std::cmp::Ord::min);
    let carrier_reserve =
        match registry.get_component_value_mut(remote.pawn, ComponentKind::AmmoReserve) {
            Ok(ComponentValue::AmmoReserve(reserve)) => Some(reserve),
            _ => None,
        };
    let mut advance = advance_quick_melee(
        component,
        carrier_reserve,
        permission,
        &mut command,
        tick,
        tick_dt.max(0.0) * 1000.0,
        false,
    );
    if advance.activation.initiated.is_some()
        && let Some(weapon) = remote.weapon
        && let Ok(ComponentValue::Weapon(hand)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
    {
        advance.hand.cut = cut_hand(hand, timer_ends(hand));
    }
    advance
}
