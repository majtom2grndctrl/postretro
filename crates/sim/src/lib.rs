//! Fixed-tick gameplay simulation and scripting host for Postretro.
//!
//! The binary owns input, audio, rendering, and presentation orchestration;
//! this crate owns the data-injected game-logic stages they drive.

#![deny(unsafe_code)]

pub mod agent_steering;
pub mod ai_host;
#[cfg(any(test, feature = "test-support"))]
pub mod alloc_probe;
pub mod attack_pools;
pub mod blocked_placement;
#[cfg(test)]
mod blocked_placement_tests;
pub mod body_line;
pub mod body_spacing;
pub mod combat_positioning;
pub mod emission;
mod fx;
pub mod ghost_audio_command;
pub mod ghost_link_commands;
mod grant;
#[cfg(not(feature = "test-support"))]
pub(crate) mod health;
#[cfg(feature = "test-support")]
pub mod health;
pub mod sky_control_command;
pub use grant::{validate_grant_layer_args, validate_resource_reference_args};
/// Install-time check of a `.damage` step's args against the vocabulary.
pub use health::reactions::validate_apply_damage_args;

/// Check a reaction step's defense references against the committed
/// vocabulary: `applyDamage`'s damage type, `grantLayer`'s layer and the
/// status verbs' status. Other
/// primitives pass. The error names the primitive.
pub fn validate_defense_reference_args(
    primitive: &str,
    args: &serde_json::Value,
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
) -> Result<(), String> {
    match primitive {
        "applyDamage" => validate_apply_damage_args(args, vocabulary)
            .map_err(|error| format!("applyDamage {error}")),
        "grantLayer" => validate_grant_layer_args(args, vocabulary),
        status_commands::APPLY_STATUS | status_commands::CLEAR_STATUS => {
            status_commands::validate_status_args(primitive, args, vocabulary)
        }
        _ => Ok(()),
    }
}
pub use transactions::validate_transaction_reference_args;
pub mod impact_effects;
pub mod impact_policy;
pub mod item_spawner;
pub mod item_taken;
pub mod level_memory;
pub mod life_state_commands;
pub mod mover_commands;
pub mod nav;
pub mod npc_lifecycle;
pub mod npc_perception;
pub mod npc_tiers;
pub mod particle_pool;
pub mod placement_occupancy;
pub mod player_events;
pub mod residual_drain;
pub mod respawn_commands;
pub mod scripting;
pub mod scripting_systems;
pub mod seam_commands;
pub mod seam_stage;
pub mod seam_system;
pub mod sim;
pub mod spawner;
pub mod sprite_collection;
pub mod status_commands;
pub(crate) mod subject_fire;
pub mod teleporter_commands;
pub mod teleporter_system;
pub mod transactions;
pub mod traps;
pub mod trigger_bindings;
pub mod trigger_commands;
pub mod trigger_direct_commands;
mod trigger_occupants;
pub mod trigger_pools;
pub mod trigger_system;
pub mod weapon;

pub(crate) use postretro_physics::{collision, kinematic_mover, movement};

pub use sim::{
    frame_timing, presentation_pool, resolve_mesh_entity_bindings,
    resolve_mesh_entity_bindings_for_entities,
};

/// Retarget the dev-tools chase agent through a narrow dev-tools facade; `agent_steering`
/// remains public for the AI boundary.
#[cfg(feature = "dev-tools")]
pub fn set_debug_agent_destination(
    registry: &mut postretro_entities::EntityRegistry,
    agent: postretro_entities::EntityId,
    destination: glam::Vec3,
) {
    agent_steering::set_destination(registry, agent, destination);
}

#[cfg(test)]
#[global_allocator]
static ALLOCATOR: alloc_probe::CountingAllocator = alloc_probe::CountingAllocator;
