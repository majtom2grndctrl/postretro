// A joined client's own cuts, over what its finished strikes left.
// See: context/lib/networking.md §Combat authority

use crate::netcode::HostCommandQueues;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};
use postretro_foundation::ActivatedWeapon;
use postretro_sim::weapon::pawn_gate::vault_spares_activation;

/// What a finished strike left on `pawn`'s weapons ends where its client cut its
/// work, a closed fire gate included. No live binding names it any more.
pub(super) fn end_finished_strikes_at_client_cuts(
    registry: &mut EntityRegistry,
    queues: &HostCommandQueues,
    client: u64,
    pawn: EntityId,
) {
    let Ok(inventory) = registry.get_component::<Inventory>(pawn).cloned() else {
        return;
    };
    let hand = inventory.active_wieldable();
    let weapons = hand
        .map(|hand| (ActivatedWeapon::InHand, hand))
        .into_iter()
        .chain(
            inventory
                .quick_weapons()
                .map(|quick| (ActivatedWeapon::Quick, quick)),
        );
    for (runs, weapon) in weapons {
        if let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
        {
            // The client runs on whatever a vault spares.
            let spared = vault_spares_activation(component);
            component.end_at_client_cut(|tick| {
                if spared {
                    queues.first_ungated_cut_after(client, runs, tick)
                } else {
                    queues.first_cut_after(client, runs, tick)
                }
            });
        }
    }
}
