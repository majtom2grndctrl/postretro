// The engine's own `fists` as a registered entity.
// See: context/lib/entity_model.md §2

use postretro_foundation::{FISTS_NAME, fists_weapon};

use super::entity::EntityTypeDescriptor;

/// The descriptor every mod registers beside its own.
pub fn fists_entity() -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        canonical_name: Some(FISTS_NAME.to_string()),
        weapon: Some(fists_weapon()),
        faction: None,
        tolerance: None,
        ghost: false,
        inventory: None,
        light: None,
        emitter: None,
        movement: None,
        npc_movement: None,
        life_states: None,
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}
