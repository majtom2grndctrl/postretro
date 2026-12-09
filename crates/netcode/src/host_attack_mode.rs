// Host acknowledgement of owner attack-mode selection presses.
// See: context/lib/networking.md §Combat authority

use postretro_entities::EntityRegistry;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_net::transport::NetServer;
use postretro_net::wire::{self, ServerAttackModeAcknowledged, ServerMessage};

use crate::command_queue::{HostCommandQueues, MovementOwners};

/// Answer each selection press this tick's resolution delivered, once the
/// weapon stage has applied or ignored it, with the mode the instance in the
/// press's slot now applies. Runs after the tick, before snapshots, on the
/// reliable-ordered Input channel the owner's presses rode.
pub fn host_acknowledge_attack_mode_selections(
    registry: &EntityRegistry,
    server: &mut NetServer,
    owners: &MovementOwners,
    queues: &mut HostCommandQueues,
) {
    for (client, acknowledgement) in attack_mode_acknowledgements(registry, owners, queues) {
        server.send_input(
            client,
            wire::encode(&ServerMessage::AttackModeAcknowledged(acknowledgement)),
        );
    }
}

/// Each delivered selection's answer and the client it goes to: the press's
/// acknowledged tick and slot, and the mode the instance there now applies.
pub(crate) fn attack_mode_acknowledgements(
    registry: &EntityRegistry,
    owners: &MovementOwners,
    queues: &mut HostCommandQueues,
) -> Vec<(u64, ServerAttackModeAcknowledged)> {
    queues
        .take_delivered_selections()
        .into_iter()
        .filter_map(|(client, delivered)| {
            let pawn = owners
                .iter()
                .find_map(|(pawn, owner)| (owner == client).then_some(pawn))?;
            let mode = registry
                .get_component::<Inventory>(pawn)
                .ok()
                .and_then(|inventory| {
                    inventory
                        .wieldables
                        .get(usize::from(delivered.slot))
                        .copied()
                        .flatten()
                })
                .and_then(|weapon| registry.get_component::<WeaponComponent>(weapon).ok())
                .map_or(
                    postretro_foundation::NO_ATTACK_MODE,
                    postretro_scripting_core::player_slots::applied_attack_mode_number,
                );
            Some((
                client,
                ServerAttackModeAcknowledged {
                    client_tick: delivered.acknowledged_tick,
                    slot: delivered.slot,
                    mode,
                },
            ))
        })
        .collect()
}
