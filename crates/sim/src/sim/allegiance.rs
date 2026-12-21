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

use crate::scripting::builtins::data_archetype::descriptor_is_player_pawn;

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
    ShotAllegiance::new(registry, friendly_fire, stamp, damage_type).verdict(registry, victim)
}

/// One shot's friendly-fire read, built once per resolve so a shot's candidate
/// walk captures the table once and allocates nothing per body. Host
/// resolution, projectile flight, client prediction and the host's refusal of
/// declared hits all ask it whether a body passes, so every machine passes the
/// same bodies and picks the same victim.
#[derive(Clone, Copy, Debug)]
pub struct ShotAllegiance<'a> {
    friendly_fire: LiveFriendlyFire<'a>,
    stamp: Option<AllegianceStamp>,
    /// The dealt type's vocabulary index, resolved as the chokepoint resolves it.
    dealt: Option<u16>,
}

impl<'a> ShotAllegiance<'a> {
    /// `stamp` and `damage_type` as for [`allegiance_gate`].
    pub fn new(
        registry: &EntityRegistry,
        friendly_fire: LiveFriendlyFire<'a>,
        stamp: Option<AllegianceStamp>,
        damage_type: Option<u16>,
    ) -> Self {
        Self {
            friendly_fire,
            stamp,
            dealt: registry.defense_vocabulary().dealt_type_index(damage_type),
        }
    }

    /// A shot whose producer names no attacker: it reads no row and passes no
    /// body.
    #[cfg(any(test, feature = "test-support"))]
    pub fn unattributed() -> ShotAllegiance<'static> {
        ShotAllegiance {
            friendly_fire: LiveFriendlyFire::engine_defaults(),
            stamp: None,
            dealt: None,
        }
    }

    pub fn verdict(&self, registry: &EntityRegistry, victim: EntityId) -> FriendlyFireVerdict {
        let Some(stamp) = self.stamp else {
            return FriendlyFireVerdict::IDENTITY;
        };
        if stamp.attacker == victim {
            return FriendlyFireVerdict::IDENTITY;
        }
        let Some(victim_faction) = entity_faction(registry, victim) else {
            return FriendlyFireVerdict::IDENTITY;
        };
        let dealt = self.dealt.and_then(|index| {
            registry
                .defense_vocabulary()
                .damage_types
                .get(usize::from(index))
                .map(|declaration| declaration.name.as_str())
        });
        self.friendly_fire
            .verdict(stamp.faction, victim_faction, dealt)
    }

    /// Whether this shot passes `body` rather than stopping on it: the one
    /// shots predicate every machine's candidate filter and the host's
    /// declared-hit refusal read.
    pub fn passes(&self, registry: &EntityRegistry, body: EntityId) -> bool {
        self.verdict(registry, body).passes
    }
}

/// Land a hit that pushes nothing, an NPC contact strike or a status tick,
/// through the gate and the damage chokepoint. Returns what the chokepoint
/// returns; a hit the row reduces to nothing never reaches it and returns
/// `false`. That return says only whether the hit landed: a contact strike
/// reduced to nothing still counts as a fired attack
/// (`AiHost::apply_contact_damage`).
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
/// the player faction for a player pawn, whatever its descriptor authors or
/// with none; else the authored faction; else the default enemy faction for a
/// brain; else none, unaligned. Weapons and projectile presentations carry
/// none. A player path alone is not a pawn: a `player_spawn` or network slot
/// whose descriptor has no player movement (an AI body, a prop) takes the
/// placement rule, as the wire classifies it a world body and a client stamps
/// it so. A pawn with no descriptor, which only a client materializes, keeps
/// the player faction. Host spawn and client materialize both decide it here,
/// so a client derives each replicated entity's faction from its class with no
/// wire field.
pub fn spawn_faction(
    spawn_path: DescriptorSpawnPath,
    descriptor: Option<&EntityTypeDescriptor>,
) -> Option<f32> {
    match spawn_path {
        DescriptorSpawnPath::PlayerSpawn | DescriptorSpawnPath::NetworkSlot
            if descriptor
                .is_none_or(|descriptor| descriptor_is_player_pawn(descriptor, spawn_path)) =>
        {
            Some(PLAYER_FACTION_INDEX)
        }
        DescriptorSpawnPath::PlayerSpawn
        | DescriptorSpawnPath::NetworkSlot
        | DescriptorSpawnPath::MapPlacement
        | DescriptorSpawnPath::RuntimeSpawn => descriptor.and_then(|descriptor| {
            descriptor.faction.or_else(|| {
                descriptor
                    .behavior
                    .is_some()
                    .then_some(DEFAULT_ENEMY_FACTION_INDEX)
            })
        }),
        DescriptorSpawnPath::DefaultWeapon | DescriptorSpawnPath::ProjectilePresentation => None,
    }
}

/// Write [`spawn_faction`] into `entity`'s state; an unaligned spawn clears
/// the field, so a client that re-materializes a body under an unaligned
/// class matches the host. A client re-arms its pawn on every owner record,
/// so an unchanged faction writes nothing.
pub fn stamp_spawn_faction(
    registry: &mut EntityRegistry,
    entity: EntityId,
    spawn_path: DescriptorSpawnPath,
    descriptor: Option<&EntityTypeDescriptor>,
) {
    let faction = spawn_faction(spawn_path, descriptor);
    let Ok(state) = registry.entity_state_mut(entity) else {
        return;
    };
    if state.get_opt(FACTION_STATE_FIELD) == faction {
        return;
    }
    match faction {
        Some(faction) => state.set(FACTION_STATE_FIELD, faction),
        None => {
            state.remove(FACTION_STATE_FIELD);
        }
    }
}
