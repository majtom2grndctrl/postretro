// What a capture run draws with: every player option at its default, the mod's
// render profile, and the runspec's reflection quality.
// See: context/lib/rendering_pipeline.md §7.8 · context/lib/player_options.md §4

use postretro_scripting_core::runtime::ModRenderProfile;
use postretro_sim::particle_pool::CollisionBudget;

use super::CaptureSection;
use crate::options::{
    FogQuality, ParticleQuality, ReflectionQuality, ShadowQuality, SurfaceDepthQuality,
};
use crate::render::Renderer;
use crate::scripting_systems::particle_render::ParticleRenderCollector;
use crate::startup::render_profile::{
    particle_collision_casts, renderer_bloom_profile, renderer_fog_step_size,
    renderer_ghost_transparency, renderer_reflection_quality, renderer_reflection_style,
    renderer_specular_style, renderer_spot_shadow_map_resolution, renderer_surface_depth_tier,
};

/// The particle casts of one tick. No viewpoint: which particles keep their
/// collision then depends on neither the player's view nor any capture's
/// camera, so adding a capture changes no other one.
pub(super) fn collision_budget() -> CollisionBudget {
    CollisionBudget {
        casts: particle_collision_casts(ParticleQuality::default()),
        viewpoint: None,
    }
}

/// Readies `renderer` before a level installs into it, which sizes shadow maps
/// and reflection targets from these, and `sprites`, which shares the particle
/// grid. Never reads the machine's saved options. Render resolution is left
/// alone: a capture draws at its own.
pub(super) fn apply(
    renderer: &mut Renderer,
    sprites: &mut ParticleRenderCollector,
    capture: &CaptureSection,
    profile: ModRenderProfile,
) {
    renderer.set_spot_shadow_map_resolution(renderer_spot_shadow_map_resolution(
        ShadowQuality::default(),
    ));
    renderer.set_fog_step_size(renderer_fog_step_size(FogQuality::default()));
    renderer.set_surface_depth(renderer_surface_depth_tier(SurfaceDepthQuality::default()));
    let reflection_quality = capture.reflection_quality.map_or(
        renderer_reflection_quality(ReflectionQuality::default()),
        |quality| quality.renderer(),
    );
    renderer.set_reflection_quality(reflection_quality);

    // Named in full, so a style added to the profile must be applied here.
    let ModRenderProfile {
        bloom: _,
        reflections,
        specular,
        ghosts,
        particles,
    } = profile;
    renderer.set_bloom_render_profile(renderer_bloom_profile(profile));
    renderer.set_fluid_reflection_style(renderer_reflection_style(reflections.style));
    renderer.set_specular_style(renderer_specular_style(specular.style));
    renderer.set_ghost_transparency(renderer_ghost_transparency(ghosts));
    renderer.set_sprite_pixels_per_meter(particles.pixels_per_meter);
    sprites.set_pixels_per_meter(particles.pixels_per_meter);
}
