// The allegiance gate: the one friendly-fire check each hit takes per victim,
// ahead of knockback and the damage chokepoint.
// See: context/lib/entity_model.md §Components (Allegiance)

use postretro_entities::{
    EntityId, EntityRegistry, EntityStateComponent, FriendlyFireVerdict, LiveFriendlyFire,
};
use postretro_foundation::FACTION_STATE_FIELD;

/// The attacker a hit's producer names, with the faction its row is read for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AllegianceStamp {
    pub attacker: EntityId,
    pub faction: f32,
}

impl AllegianceStamp {
    /// `attacker`'s stamp from its faction now; `None` when it is unaligned.
    pub fn current(registry: &EntityRegistry, attacker: EntityId) -> Option<Self> {
        entity_faction(registry, attacker).map(|faction| Self { attacker, faction })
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

/// The friendly-fire verdict for one hit on `victim`. `stamp` is the attacker
/// the producer names, `None` when it names none or an unaligned one;
/// `damage_type` is the producer's, resolved as the damage chokepoint resolves
/// it. A missing stamp, a self-hit (which `selfDamage` governs) and an
/// unaligned victim each read no row and take the identity verdict.
pub fn allegiance_gate(
    registry: &EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    stamp: Option<AllegianceStamp>,
    victim: EntityId,
    damage_type: Option<u16>,
) -> FriendlyFireVerdict {
    let Some(stamp) = stamp else {
        return FriendlyFireVerdict::IDENTITY;
    };
    if stamp.attacker == victim {
        return FriendlyFireVerdict::IDENTITY;
    }
    let Some(victim_faction) = entity_faction(registry, victim) else {
        return FriendlyFireVerdict::IDENTITY;
    };
    let vocabulary = registry.defense_vocabulary();
    let dealt = vocabulary
        .dealt_type_index(damage_type)
        .map(|index| vocabulary.damage_types[usize::from(index)].name.as_str());
    friendly_fire.verdict(stamp.faction, victim_faction, dealt)
}
