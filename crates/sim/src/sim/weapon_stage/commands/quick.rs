// A pawn's quick-melee weapon on one host tick: decide and advance it before the
// weapon in hand, whatever that hand holds.
// See: context/lib/entity_model.md §Components (Weapon activations)

use super::shot::{ResolvedTick, ShotScene, ShotWeapon, resolve_weapon_tick};
use super::*;
use crate::weapon::execution::ActivationCommand;
use crate::weapon::quick_melee::{
    HandTick, QuickMeleeAdvance, QuickMeleeTick, advance_quick_melee, hand_permission,
};
use postretro_entities::components::inventory::QUICK_MELEE_SLOT;

/// Run the quick weapon's part of `command`, writing it back to the registry.
/// `None` when the pawn has no quick weapon; no resolved tick when it swung
/// nothing.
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
    let quick = inventory?.quick_melee?;
    let mut component = registry
        .get_component::<WeaponComponent>(quick)
        .ok()?
        .clone();
    let permission = hand_permission(hand.as_deref(), tick);
    let mut advance = advance_quick_melee(
        &mut component,
        hand,
        permission,
        &mut command,
        tick,
        tick_dt.max(0.0) * 1000.0,
        false,
    );
    let swung =
        advance.activation.authorization.is_some() || advance.activation.open_strike.is_some();
    let resolved = swung.then(|| {
        resolve_weapon_tick(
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
        )
    });
    let _ = registry.set_component(quick, component);
    Some((advance.hand, resolved))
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
    let tick_of = |weapon: &WeaponComponent| QuickMeleeTick {
        hand_timer_ends: crate::sim::reload::timer_expires_this_tick(weapon, tick_dt),
        ..tick
    };
    let permission = registry
        .get_component::<Inventory>(remote.pawn)
        .ok()
        .into_iter()
        .flat_map(|inventory| inventory.wieldables.iter().flatten())
        .filter_map(|&weapon| registry.get_component::<WeaponComponent>(weapon).ok())
        .map(|weapon| hand_permission(Some(weapon), tick_of(weapon)))
        .fold(hand_permission(None, tick), std::cmp::Ord::min);
    let mut hand = remote
        .weapon
        .and_then(|weapon| registry.get_component::<WeaponComponent>(weapon).ok())
        .cloned();
    let tick = hand.as_ref().map_or(tick, tick_of);
    let advance = advance_quick_melee(
        component,
        hand.as_mut(),
        permission,
        &mut command,
        tick,
        tick_dt.max(0.0) * 1000.0,
        false,
    );
    if advance.hand.cut.is_some()
        && let (Some(weapon), Some(hand)) = (remote.weapon, hand)
    {
        let _ = registry.set_component(weapon, hand);
    }
    advance
}
