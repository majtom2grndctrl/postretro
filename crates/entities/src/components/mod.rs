// Component barrel for script-facing structs and engine-owned runtime state.
// Governing context: context/lib/entity_model.md

pub mod action_prompt;
pub mod agent;
pub mod allegiance;
pub mod ammo_reserve;
pub mod animation;
pub mod attack_pool;
pub mod billboard_emitter;
pub mod brain;
mod contributor_ledger;
mod damage_perception;
pub mod defense_layers;
pub mod deferred_effect;
pub mod emissive_volume;
pub mod entity_state;
pub mod fog_volume;
pub mod ghost_link;
pub mod grant;
pub mod health;
pub mod hit_volume;
pub mod immersion;
mod impact_dispatch;
pub mod inventory;
pub mod item_spawn;
pub mod kinematic_mover;
pub mod light;
pub mod limits;
pub mod mesh;
pub mod player_movement;
pub mod projectile;
pub mod projectile_trap;
pub mod seam;
pub mod spawner;
pub mod sprite_visual;
pub mod statuses;
pub mod teleporter;
pub mod touchable;
pub mod trigger_volume;
pub mod weapon;
pub mod weapon_resource;
pub mod weapon_speed;
pub mod wieldable_state;

pub mod map_ordinal;
