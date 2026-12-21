// A hit's allegiance stamp: the attacker its producer names and the faction its
// friendly-fire row is read for.
// See: context/lib/entity_model.md §Components (Allegiance)

use postretro_foundation::FACTION_STATE_FIELD;

use super::entity_state::EntityStateComponent;
use crate::registry::{EntityId, EntityRegistry};

/// Frozen when the shot, projectile or status instance is created, so a hit
/// landing after its attacker left still reads its row (pins P3, P5). `None`
/// wherever one is carried means no attacker, or an unaligned one: the hit
/// reads no row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AllegianceStamp {
    /// May have left. The gate compares it with the victim only, so a self-hit
    /// stays one.
    pub attacker: EntityId,
    pub faction: f32,
}

impl AllegianceStamp {
    /// `attacker`'s stamp from its faction now; `None` when it is unaligned.
    pub fn current(registry: &EntityRegistry, attacker: EntityId) -> Option<Self> {
        Self::frozen(attacker, entity_faction(registry, attacker))
    }

    /// A stamp from a faction read earlier, as a shot or projectile holds it.
    pub fn frozen(attacker: EntityId, faction: Option<f32>) -> Option<Self> {
        faction.map(|faction| Self { attacker, faction })
    }
}

/// An entity's faction index; `None` when it is unaligned. An unset field is
/// unaligned, never the player faction its zero index reads as.
pub fn entity_faction(registry: &EntityRegistry, entity: EntityId) -> Option<f32> {
    registry
        .get_component::<EntityStateComponent>(entity)
        .ok()
        .and_then(|state| state.get_opt(FACTION_STATE_FIELD))
}
