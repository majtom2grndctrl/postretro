// Per-frame systems that bridge the scripting surface to other engine
// subsystems. Each system is plain data-and-logic — no wgpu types, no input
// handles — the owning subsystem (renderer, audio, …) consumes the system's
// outputs through a narrow API.
//
// See: context/lib/scripting.md

pub mod flash_decay;
#[cfg(test)]
mod group_command_tests;
pub mod health;
pub mod hit_zones;
pub(crate) mod hittable_lookup;
pub mod mesh_anim;
pub mod muzzle_pose;
pub mod particle_sim;
pub mod press_prompts;
pub mod reaction_scheduler;
#[cfg(test)]
mod reaction_scheduler_ordering_tests;
pub mod shake_decay;
pub mod slot_accumulators;
#[cfg(test)]
mod spawner_member_tests;
pub mod system_reactions;
#[cfg(test)]
mod system_step_tests;
pub mod trigger_volume_bridge;
pub mod ui_proxy;
pub mod vignette_decay;
pub mod weapon_mounts;

/// Linear-interpolated curve evaluation over `[0, 1]`. Shared by the emitter
/// bridge (spin animation) and the particle sim (size/opacity curves). Empty
/// curve defaults to `1.0` — unreachable from script, reserved for Rust-side
/// defaulting.
pub fn eval_curve(curve: &[f32], t: f32) -> f32 {
    if curve.is_empty() {
        return 1.0;
    }
    if curve.len() == 1 {
        return curve[0];
    }
    let s = t * (curve.len() - 1) as f32;
    let i = s.floor() as usize;
    let frac = s - i as f32;
    let a = curve[i];
    let b = curve[(i + 1).min(curve.len() - 1)];
    a * (1.0 - frac) + b * frac
}

/// [`eval_curve`] over colours, component by component. Empty is white.
pub fn eval_color_curve(curve: &[[f32; 3]], t: f32) -> [f32; 3] {
    let Some(&last) = curve.last() else {
        return [1.0; 3];
    };
    let s = t * (curve.len() - 1) as f32;
    let i = (s.floor() as usize).min(curve.len() - 1);
    let next = curve.get(i + 1).copied().unwrap_or(last);
    let frac = s - i as f32;
    std::array::from_fn(|c| curve[i][c] * (1.0 - frac) + next[c] * frac)
}
