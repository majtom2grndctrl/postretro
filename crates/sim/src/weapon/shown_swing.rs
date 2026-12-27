// Which of a pawn's two weapons shows its swing: the quick-melee weapon or the
// one in hand. Presentation only.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};

/// Leave at most one swing shown on `pawn`: the later one. Call once a tick,
/// after both of its weapons ran.
///
/// A swing outlasts its strike, so the pawn may act again under it. A quick
/// swing gives way as soon as the weapon in hand starts anything at all.
/// `hand_started` says it began an activation this tick, which a one-tick shot
/// leaves no trace of.
pub fn settle_shown_swings(registry: &mut EntityRegistry, pawn: EntityId, hand_started: bool) {
    let Ok(inventory) = registry.get_component::<Inventory>(pawn) else {
        return;
    };
    let (Some(quick), hand) = (inventory.quick_melee, inventory.active_wieldable()) else {
        return;
    };
    let read = |weapon| registry.get_component::<WeaponComponent>(weapon).ok();
    let Some((_, quick_age)) = read(quick).and_then(WeaponComponent::swing_begun) else {
        return;
    };
    let Some((hand, component)) = hand.and_then(|hand| Some((hand, read(hand)?))) else {
        return;
    };
    let hand_acts = hand_started
        || !matches!(
            component.state,
            WieldableState::Idle | WieldableState::Chained(_)
        );
    let hand_swings = component.swing_begun();
    if hand_acts || hand_swings.is_some_and(|(_, age)| age < quick_age) {
        drop_swing(registry, quick);
    } else if hand_swings.is_some() {
        drop_swing(registry, hand);
    }
}

/// End the quick swing `pawn` shows, as it begins to change weapons. A switch that
/// takes no time never shows as a state of the weapon it leaves.
pub fn drop_quick_swing(registry: &mut EntityRegistry, pawn: EntityId) {
    let inventory = registry.get_component::<Inventory>(pawn).ok();
    if let Some(quick) = inventory.and_then(|inventory| inventory.quick_melee) {
        drop_swing(registry, quick);
    }
}

fn drop_swing(registry: &mut EntityRegistry, weapon: EntityId) {
    if let Ok(ComponentValue::Weapon(component)) =
        registry.get_component_value_mut(weapon, ComponentKind::Weapon)
    {
        component.swing = None;
    }
}

/// The quick-melee weapon of `pawn`, while its swing is what the pawn shows.
pub fn quick_swing(
    registry: &EntityRegistry,
    pawn: EntityId,
) -> Option<(EntityId, &WeaponComponent)> {
    let quick = registry
        .get_component::<Inventory>(pawn)
        .ok()?
        .quick_melee?;
    let component = registry.get_component::<WeaponComponent>(quick).ok()?;
    component.swing_begun()?;
    Some((quick, component))
}
