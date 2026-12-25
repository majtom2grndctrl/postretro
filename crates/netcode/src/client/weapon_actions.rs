// The weapon action each pawn's snapshots carry, kept as received.
// See: context/lib/networking.md §Combat authority

use std::collections::HashMap;

use postretro_net::wire::{ComponentPayload, NetworkId, WireWeaponAction};

use super::ClientReplication;

/// A pawn's weapon action in the newest applied snapshot that spoke for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObservedWeaponAction {
    /// `None` while the pawn runs no timed action.
    pub action: Option<WireWeaponAction>,
    /// The carrying snapshot's server tick, in the unit of the action's start.
    pub server_tick: u32,
    /// Whether that snapshot named the pawn as this client's own.
    pub owned: bool,
}

#[derive(Debug, Default)]
pub(super) struct ObservedWeaponActions(HashMap<NetworkId, ObservedWeaponAction>);

impl ObservedWeaponActions {
    /// Only a record that carries movement state speaks for the action: without
    /// it, no action means nothing was said.
    pub(super) fn observe(
        &mut self,
        network_id: NetworkId,
        components: &[ComponentPayload],
        observed: ObservedWeaponAction,
    ) {
        if components
            .iter()
            .any(|payload| matches!(payload, ComponentPayload::PlayerMovementState(_)))
        {
            self.0.insert(network_id, observed);
        }
    }

    pub(super) fn forget(&mut self, network_id: NetworkId) {
        self.0.remove(&network_id);
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

impl ClientReplication {
    /// The newest weapon action received for a pawn, this client's own included;
    /// `None` before any snapshot spoke for it. It is not delayed to the render
    /// tick: compare its ticks with the tick being drawn.
    pub fn observed_weapon_action(&self, network_id: NetworkId) -> Option<ObservedWeaponAction> {
        self.observed_weapon_actions.0.get(&network_id).copied()
    }
}

#[cfg(test)]
#[path = "weapon_actions_tests.rs"]
mod tests;
