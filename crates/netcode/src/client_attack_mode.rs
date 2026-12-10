// Owner attack-mode convergence: the client's unacknowledged selection presses
// and the host's acknowledgements of them.
// See: context/lib/networking.md §Combat authority

use postretro_entities::components::inventory::Inventory;
use postretro_entities::{ComponentKind, ComponentValue, EntityRegistry};
use postretro_net::wire::ServerAttackModeAcknowledged;

use crate::prediction::client_tick_le;

/// The owner's selection presses the host has not yet answered, and the
/// answers its Input drain retained this frame.
#[derive(Debug, Default)]
pub struct ClientAttackModeSelections {
    /// Newest press tick sent and not yet acknowledged.
    latest_unacknowledged: Option<u32>,
    acknowledgements: Vec<ServerAttackModeAcknowledged>,
}

/// Bound on acknowledgements retained between two frames' resolutions; only
/// the newest one can settle the owner, so older ones are dropped first.
const MAX_RETAINED_ACKNOWLEDGEMENTS: usize = 64;

impl ClientAttackModeSelections {
    /// Record a press the owner's prediction applied and sent on `tick`.
    pub fn record_press(&mut self, tick: u32) {
        self.latest_unacknowledged = Some(tick);
    }

    /// Whether a press the host has not answered is outstanding.
    pub fn is_pending(&self) -> bool {
        self.latest_unacknowledged.is_some()
    }

    pub(crate) fn retain(&mut self, acknowledgement: ServerAttackModeAcknowledged) {
        if self.acknowledgements.len() == MAX_RETAINED_ACKNOWLEDGEMENTS {
            self.acknowledgements.remove(0);
        }
        self.acknowledgements.push(acknowledgement);
    }

    /// Drop presses and answers that belong to a participation now gone: the
    /// carried loadout, not an unapplied press, names the next level's mode.
    pub(crate) fn clear(&mut self) {
        self.latest_unacknowledged = None;
        self.acknowledgements.clear();
    }

    /// Settle the owner against the host's answers, in arrival order. An
    /// answer through the newest press ends the owner's prediction: where the
    /// host's instance applies another listed mode (a press it ignored, or one
    /// its bound dropped), the owner adopts it, with no hold and no cue, and no
    /// instance awaits an answer any longer. An answer from before the newest
    /// press never rewinds the owner. Returns whether the owner's applied mode
    /// changed.
    pub fn resolve(&mut self, registry: &mut EntityRegistry) -> bool {
        let mut changed = false;
        for acknowledgement in std::mem::take(&mut self.acknowledgements) {
            if let Some(latest) = self.latest_unacknowledged {
                if !client_tick_le(latest, acknowledgement.client_tick) {
                    continue;
                }
                self.latest_unacknowledged = None;
                settle_unanswered_selections(registry);
            }
            changed |= adopt_host_mode(registry, acknowledgement);
        }
        changed
    }
}

/// Clear every owner instance's unanswered press: the host has answered the
/// newest, so a later row naming a new host instance hands it the host's mode.
fn settle_unanswered_selections(registry: &mut EntityRegistry) {
    let Some(wieldables) = registry.local_player_movement_pawn().and_then(|pawn| {
        registry
            .get_component::<Inventory>(pawn)
            .ok()
            .map(|inventory| inventory.wieldables)
    }) else {
        return;
    };
    for weapon in wieldables.into_iter().flatten() {
        if let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
        {
            component.selection_unanswered = false;
        }
    }
}

/// Apply the host's mode to the owner's instance in the acknowledged slot.
fn adopt_host_mode(
    registry: &mut EntityRegistry,
    acknowledgement: ServerAttackModeAcknowledged,
) -> bool {
    let Some(weapon) = registry.local_player_movement_pawn().and_then(|pawn| {
        registry
            .get_component::<Inventory>(pawn)
            .ok()
            .and_then(|inventory| {
                inventory
                    .wieldables
                    .get(usize::from(acknowledgement.slot))
                    .copied()
                    .flatten()
            })
    }) else {
        return false;
    };
    let Ok(ComponentValue::Weapon(component)) =
        registry.get_component_value_mut(weapon, ComponentKind::Weapon)
    else {
        return false;
    };
    let Some(index) =
        crate::weapon::mode_selection::listed_attack_mode(component, acknowledgement.mode)
    else {
        return false;
    };
    component.apply_attack_mode(index)
}

#[cfg(test)]
#[path = "client_attack_mode_tests.rs"]
mod tests;
