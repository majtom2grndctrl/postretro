//! Binary-side frame bridges plus the fixed-tick scripting handlers in sim.

pub(crate) use postretro_sim::scripting_systems::{
    flash_decay, hit_zones, mesh_anim, particle_sim, reaction_scheduler, shake_decay,
    slot_accumulators, system_reactions, trigger_volume_bridge, ui_proxy, vignette_decay,
    weapon_mounts,
};

pub(crate) fn eval_curve(curve: &[f32], t: f32) -> f32 {
    postretro_sim::scripting_systems::eval_curve(curve, t)
}

#[path = "scripting/frame_systems/action_layer.rs"]
mod action_layer;
#[path = "scripting/frame_systems/attachments.rs"]
pub(crate) mod attachments;
#[path = "scripting/frame_systems/billboard_ghost_render.rs"]
pub(crate) mod billboard_ghost_render;
#[path = "scripting/frame_systems/curve_sample.rs"]
pub(crate) mod curve_sample;
#[path = "scripting/frame_systems/emissive_volume_bridge.rs"]
pub(crate) mod emissive_volume_bridge;
#[path = "scripting/frame_systems/emitter_bridge.rs"]
pub(crate) mod emitter_bridge;
#[path = "scripting/frame_systems/fog_volume_bridge.rs"]
pub(crate) mod fog_volume_bridge;
#[path = "scripting/frame_systems/ghost_render.rs"]
pub(crate) mod ghost_render;
#[path = "scripting/frame_systems/input_mode.rs"]
pub(crate) mod input_mode;
#[path = "scripting/frame_systems/light_bridge.rs"]
pub(crate) mod light_bridge;
#[path = "scripting/frame_systems/mesh_render.rs"]
pub(crate) mod mesh_render;
#[path = "scripting/frame_systems/mover_ghost_render.rs"]
pub(crate) mod mover_ghost_render;
#[path = "scripting/frame_systems/particle_render.rs"]
pub(crate) mod particle_render;
#[path = "scripting/frame_systems/presentation_cells.rs"]
pub(crate) mod presentation_cells;
#[path = "scripting/frame_systems/resample.rs"]
mod resample;

#[path = "scripting/frame_systems/presentation_bindings.rs"]
pub(crate) mod presentation_bindings;

#[cfg(test)]
#[path = "scripting/frame_systems/presentation_capture_tests.rs"]
mod presentation_capture_tests;

#[path = "scripting/frame_systems/viewmodel_arms.rs"]
pub(crate) mod viewmodel_arms;
#[path = "scripting/frame_systems/viewmodel_render.rs"]
pub(crate) mod viewmodel_render;
