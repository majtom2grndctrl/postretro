// The allegiance gate: the one friendly-fire check each hit takes per victim,
// ahead of knockback and the damage chokepoint; and the faction an entity
// carries from spawn.
// See: context/lib/entity_model.md §Components (Allegiance)

use postretro_entities::components::health::{DamageContext, apply_damage_with_context};
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{
    DEFAULT_ENEMY_FACTION_INDEX, EntityId, EntityRegistry, FriendlyFireVerdict, LiveFriendlyFire,
    PLAYER_FACTION_INDEX,
};
use postretro_foundation::{DamagePayload, FACTION_STATE_FIELD};
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;

pub use postretro_entities::components::allegiance::{AllegianceStamp, entity_faction};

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

/// Land a hit that pushes nothing, an NPC contact strike or a status tick,
/// through the gate and the damage chokepoint. Returns what the chokepoint
/// returns; a hit the row reduces to nothing never reaches it.
pub fn apply_gated_damage(
    registry: &mut EntityRegistry,
    friendly_fire: LiveFriendlyFire<'_>,
    stamp: Option<AllegianceStamp>,
    target: EntityId,
    payload: &DamagePayload,
    mut context: DamageContext,
) -> bool {
    let verdict = allegiance_gate(registry, friendly_fire, stamp, target, payload.damage_type);
    if verdict.is_reduced_to_nothing() {
        return false;
    }
    context.damage_scale = verdict.damage_scale;
    context.registers = verdict.registers;
    context.stamp = stamp;
    apply_damage_with_context(registry, target, payload, context)
}

/// The faction an entity spawned from `descriptor` on `spawn_path` carries:
/// the player faction for a player pawn, whatever its descriptor authors;
/// else the authored faction; else the default enemy faction for a brain;
/// else none, unaligned. Weapons and projectile presentations carry none.
/// Host spawn and client materialize both decide it here.
pub fn spawn_faction(
    spawn_path: DescriptorSpawnPath,
    descriptor: &EntityTypeDescriptor,
) -> Option<f32> {
    match spawn_path {
        DescriptorSpawnPath::PlayerSpawn | DescriptorSpawnPath::NetworkSlot => {
            Some(PLAYER_FACTION_INDEX)
        }
        DescriptorSpawnPath::MapPlacement | DescriptorSpawnPath::RuntimeSpawn => {
            descriptor.faction.or_else(|| {
                descriptor
                    .behavior
                    .is_some()
                    .then_some(DEFAULT_ENEMY_FACTION_INDEX)
            })
        }
        DescriptorSpawnPath::DefaultWeapon | DescriptorSpawnPath::ProjectilePresentation => None,
    }
}

/// Write [`spawn_faction`] into `entity`'s state; an unaligned spawn leaves
/// the field unset.
pub fn stamp_spawn_faction(
    registry: &mut EntityRegistry,
    entity: EntityId,
    spawn_path: DescriptorSpawnPath,
    descriptor: &EntityTypeDescriptor,
) {
    if let Some(faction) = spawn_faction(spawn_path, descriptor)
        && let Ok(state) = registry.entity_state_mut(entity)
    {
        state.set(FACTION_STATE_FIELD, faction);
    }
}
