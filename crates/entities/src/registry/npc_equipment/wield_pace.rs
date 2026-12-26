// The speed an NPC's `wield` activity plays its state at. It outlives the switch
// that latched it, so it lives beside that record rather than in it.
// See: context/lib/entity_model.md §Components (Weapon speed), §7c.

use super::*;
use crate::components::brain::TravelVariant;

/// Held from a `wield` entry whose clip times its swap until that activity ends.
#[derive(Debug, Clone, PartialEq)]
pub struct NpcWieldPace {
    /// The owning activity's depth: an entry at or above it ends the pace.
    pub depth: usize,
    /// The state the activity draws, without a travel suffix.
    pub state: String,
    /// The switch speed its lower latched.
    pub speed: f32,
}

impl NpcWieldPace {
    /// The scale a drawn `state` plays at: the latched speed on the state the
    /// `wield` draws, any travel variant included, and 1 on any other, such as a
    /// flinch or an airborne clip.
    pub fn rate_scale(&self, state: &str) -> f32 {
        match TravelVariant::of_state(&self.state, state) {
            Some(_) => self.speed,
            None => 1.0,
        }
    }
}

impl NpcCarriedEquipment {
    pub fn wield_pace(&self) -> Option<&NpcWieldPace> {
        self.wield_pace.as_ref()
    }
}

impl EntityRegistry {
    /// Every NPC carrying equipment, in no particular order.
    pub fn npc_equipment_entries(
        &self,
    ) -> impl Iterator<Item = (EntityId, &NpcCarriedEquipment)> + '_ {
        self.npc_equipment
            .entries
            .iter()
            .map(|(&id, equipment)| (id, equipment))
    }

    /// A `wield` activity at `depth`, whose animation is `state`, now times the
    /// running switch: it plays at the speed that switch's lower latched. No-op
    /// without a latched switch.
    pub fn begin_npc_wield_pace(&mut self, id: EntityId, depth: usize, state: &str) {
        if let Some(equipment) = self.npc_equipment.entries.get_mut(&id)
            && let Some(speed) = equipment
                .switch
                .as_ref()
                .and_then(|switch| switch.lower_speed)
        {
            equipment.wield_pace = Some(NpcWieldPace {
                depth,
                state: state.to_owned(),
                speed,
            });
        }
    }

    pub fn end_npc_wield_pace(&mut self, id: EntityId) {
        if let Some(equipment) = self.npc_equipment.entries.get_mut(&id) {
            equipment.wield_pace = None;
        }
    }
}
