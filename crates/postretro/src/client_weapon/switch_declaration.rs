// What a client's switch declaration says about its own lower and raise.
// See: context/lib/networking.md §Combat authority (Remote equip follows client ticks)

use crate::sim::EquipDurations;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{EntityId, EntityRegistry};

/// The durations an accepted switch to `slot` declares. The switch origin names
/// the outgoing weapon even when a zero lower has already repointed the hand.
pub(crate) fn declared_equip_durations(
    registry: &EntityRegistry,
    pawn: EntityId,
    slot: usize,
) -> EquipDurations {
    let weapon_in = |slot: usize| {
        let inventory = registry.get_component::<Inventory>(pawn).ok()?;
        let weapon = inventory.wieldables.get(slot).copied().flatten()?;
        registry.get_component::<WeaponComponent>(weapon).ok()
    };
    let origin = registry
        .get_component::<Inventory>(pawn)
        .ok()
        .and_then(|inventory| inventory.switch_origin);
    EquipDurations {
        lower_ms: origin
            .and_then(weapon_in)
            .map_or(0, |weapon| weapon.lower_ms),
        raise_ms: weapon_in(slot).map_or(0, |weapon| weapon.raise_ms),
    }
}
