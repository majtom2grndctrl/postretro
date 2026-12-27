// A joined client's closed fire gate, over what its finished strikes left.
// See: context/lib/networking.md §Combat authority

use crate::netcode::HostCommandQueues;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};
use postretro_sim::weapon::pawn_gate::vault_spares_activation;

/// What a finished strike left on `pawn`'s weapons ends where a closed fire gate
/// ended it for its client. No live binding names it any more.
pub(super) fn end_finished_strikes_at_closed_gate(
    registry: &mut EntityRegistry,
    queues: &HostCommandQueues,
    client: u64,
    pawn: EntityId,
) {
    let Ok(inventory) = registry.get_component::<Inventory>(pawn) else {
        return;
    };
    let weapons = [inventory.active_wieldable(), inventory.quick_melee];
    for weapon in weapons.into_iter().flatten() {
        if let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
            // The client runs on whatever a vault spares.
            && !vault_spares_activation(component)
        {
            component.end_at_closed_gate(|tick| queues.first_closed_gate_after(client, tick));
        }
    }
}
