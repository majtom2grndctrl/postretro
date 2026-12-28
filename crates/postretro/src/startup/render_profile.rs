// App-boundary mappings from player/mod options to renderer-owned settings.
// See: context/lib/rendering_pipeline.md §7.3a, §7.8 · context/lib/player_options.md §4

use postretro_scripting_core::runtime::{
    ModBloomResolution, ModGhostTransparency, ModReflectionStyle, ModRenderProfile,
    ModSpecularStyle,
};

use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;
use postretro_render_cpu::frame_uniforms::SpecularStyle;
use postretro_render_cpu::ghost_transparency::GhostTransparency;
use postretro_render_cpu::render_extent::RenderResolutionPolicy;
use postretro_render_cpu::surface_depth::{
    SurfaceDepthQuality as RendererSurfaceDepthQuality, SurfaceDepthTier,
};

use crate::App;
use crate::options::{
    FogQuality, ParticleQuality, ReflectionQuality, RenderResolution, ShadowQuality,
    SurfaceDepthQuality,
};
use crate::render::{BloomRenderProfile, BloomResolution};

/// Translate the persisted shadow tier into the spot-shadow allocation used by
/// the renderer's next full construction or level install. Cube shadows and
/// pool-slot count are deliberately outside this profile.
pub(crate) const fn renderer_spot_shadow_map_resolution(quality: ShadowQuality) -> u32 {
    match quality {
        ShadowQuality::Low => 512,
        ShadowQuality::Medium => 768,
        ShadowQuality::High => 1024,
    }
}

/// Translate the persisted fog tier into the live ray-march step size.
pub(crate) const fn renderer_fog_step_size(quality: FogQuality) -> f32 {
    match quality {
        FogQuality::Low => 1.0,
        FogQuality::Medium => 0.5,
        FogQuality::High => 0.25,
    }
}

/// How far Surface Depth reaches while it is on, as a multiple of every
/// material's own fade distance: at the usual 10 m, 100 m.
const SURFACE_DEPTH_RANGE: f32 = 10.0;

/// The renderer's Surface Depth tier for the player's switch. The `match` is
/// exhaustive with no `_` arm on purpose: a new state must fail to compile here
/// rather than silently pick a reach.
///
/// The option and the renderer's tier are separate types because
/// `PlayerOptions` is a serde TOML type and `postretro-render-cpu` carries no
/// serde dependency — the same split the bloom profile already uses. This
/// chokepoint is the only place they meet, so option storage and the UI never
/// own renderer vocabulary.
pub(crate) const fn renderer_surface_depth_tier(quality: SurfaceDepthQuality) -> SurfaceDepthTier {
    match quality {
        SurfaceDepthQuality::Off => SurfaceDepthTier {
            quality: RendererSurfaceDepthQuality::Off,
            range: 1.0,
        },
        SurfaceDepthQuality::On => SurfaceDepthTier {
            quality: RendererSurfaceDepthQuality::On,
            range: SURFACE_DEPTH_RANGE,
        },
    }
}

/// Translate the persisted reflection tier into the renderer's own vocabulary.
/// The `match` is exhaustive with no `_` arm: a new tier must fail to compile
/// here rather than silently pick a target fraction. The two enums are
/// separate for Surface Depth's reason: render-cpu carries no serde.
pub(crate) const fn renderer_reflection_quality(
    quality: ReflectionQuality,
) -> FluidReflectionQuality {
    match quality {
        ReflectionQuality::Off => FluidReflectionQuality::Off,
        ReflectionQuality::Low => FluidReflectionQuality::Low,
        ReflectionQuality::Medium => FluidReflectionQuality::Medium,
        ReflectionQuality::High => FluidReflectionQuality::High,
        ReflectionQuality::VeryHigh => FluidReflectionQuality::VeryHigh,
        ReflectionQuality::Ultra => FluidReflectionQuality::Ultra,
    }
}

/// The collision casts particles may make in one rendered frame at the player's
/// tier. The particle step reads it, not the renderer. The `match` is
/// exhaustive with no `_` arm: a new tier must fail to compile here rather than
/// silently pick a limit.
pub(crate) const fn particle_collision_casts(quality: ParticleQuality) -> usize {
    match quality {
        ParticleQuality::Low => 200,
        ParticleQuality::Medium => 400,
        ParticleQuality::High => 750,
    }
}

/// Auto's scene-row cap. Player-options policy, not a renderer constant: it
/// bounds visible pixel size on large 1× panels, so it reaches the renderer only
/// through [`renderer_render_resolution`].
pub(crate) const AUTO_MAX_SCENE_ROWS: u32 = 1440;

/// Translate the persisted render resolution into the renderer's policy. The
/// `match` is exhaustive with no `_` arm: a new option value must fail to
/// compile here rather than silently pick a divisor.
pub(crate) const fn renderer_render_resolution(
    resolution: RenderResolution,
) -> RenderResolutionPolicy {
    match resolution {
        RenderResolution::Auto => RenderResolutionPolicy::Auto {
            max_scene_rows: AUTO_MAX_SCENE_ROWS,
        },
        RenderResolution::Native => RenderResolutionPolicy::Fixed { divisor: 1 },
        RenderResolution::Half => RenderResolutionPolicy::Fixed { divisor: 2 },
        RenderResolution::Third => RenderResolutionPolicy::Fixed { divisor: 3 },
        RenderResolution::Quarter => RenderResolutionPolicy::Fixed { divisor: 4 },
    }
}

/// Translate the scripting-core (CPU-only) render profile into the renderer's
/// own profile. This is the single named chokepoint between the two
/// vocabularies, so the renderer type never reaches scripting-core.
///
/// The resolution `match` is exhaustive with no `_` arm on purpose: a newly
/// authored resolution must fail to compile here rather than silently degrade
/// to half.
pub(crate) fn renderer_bloom_profile(profile: ModRenderProfile) -> BloomRenderProfile {
    BloomRenderProfile {
        resolution: match profile.bloom.resolution {
            ModBloomResolution::Half => BloomResolution::Half,
            ModBloomResolution::Quarter => BloomResolution::Quarter,
            ModBloomResolution::Eighth => BloomResolution::Eighth,
        },
        pixelated: profile.bloom.pixelated,
    }
}

/// Translate the authored fluid reflection style into the renderer's. The
/// `match` is exhaustive with no `_` arm: a new authored style must fail to
/// compile here rather than silently draw pixel.
pub(crate) const fn renderer_reflection_style(style: ModReflectionStyle) -> FluidReflectionStyle {
    match style {
        ModReflectionStyle::Pixel => FluidReflectionStyle::Pixel,
        ModReflectionStyle::Smooth => FluidReflectionStyle::Smooth,
    }
}

/// Translate the authored specular style into the renderer's. The `match` is
/// exhaustive with no `_` arm: a new authored style must fail to compile here
/// rather than silently draw pixel.
pub(crate) const fn renderer_specular_style(style: ModSpecularStyle) -> SpecularStyle {
    match style {
        ModSpecularStyle::Pixel => SpecularStyle::Pixel,
        ModSpecularStyle::Smooth => SpecularStyle::Smooth,
    }
}

/// Translate the authored ghost transparency into the renderer's. The `match`
/// is exhaustive with no `_` arm: a new authored mode must fail to compile
/// here rather than silently blend.
pub(crate) const fn renderer_ghost_transparency(mode: ModGhostTransparency) -> GhostTransparency {
    match mode {
        ModGhostTransparency::Blend => GhostTransparency::Blend,
        ModGhostTransparency::Dither => GhostTransparency::Dither,
    }
}

impl App {
    /// Retain the player's spot-shadow tier in renderer boot state. A live full
    /// renderer is deliberately left untouched; `install_level_geometry`
    /// consumes the retained value at the next level boundary.
    pub(crate) fn configure_player_shadow_quality(&mut self, quality: ShadowQuality) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_spot_shadow_map_resolution(renderer_spot_shadow_map_resolution(quality));
        }
    }

    /// Apply the player's fog tier through the renderer-owned live uniform
    /// seam. Boot-only renderers have no fog pass yet, so full-init callers
    /// invoke this after construction.
    pub(crate) fn apply_player_fog_quality(&mut self, quality: FogQuality) {
        if let Some(renderer) = self.renderer.as_mut()
            && renderer.is_full_ready()
        {
            renderer.set_fog_step_size(renderer_fog_step_size(quality));
        }
    }

    /// Apply the player's Surface Depth switch.
    ///
    /// Unlike the shadow tier this is fully live: the renderer rewrites every
    /// installed material's uniform buffer, so a change takes effect on the
    /// next frame with no level reload. It is also safe with no level loaded
    /// and before full init — the renderer retains the value in boot state and
    /// the next `install_textures` builds its materials with it.
    ///
    /// A `None` renderer (pre-window boot, or suspended) is a no-op; boot
    /// re-applies the state from `PlayerOptions` once a renderer exists.
    pub(crate) fn apply_player_surface_depth_quality(&mut self, quality: SurfaceDepthQuality) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_surface_depth(renderer_surface_depth_tier(quality));
        }
    }

    /// Apply the player's fluid reflection tier. Live, and safe before full init
    /// and with no level loaded: the renderer keeps the tier in boot state, and
    /// full init and each fluid install consult it. Setting the tier it already
    /// holds builds nothing, so the install-time re-apply is free.
    ///
    /// A `None` renderer (pre-window boot, or suspended) is a no-op; resume
    /// replays full init, which re-applies the tier from `PlayerOptions`.
    pub(crate) fn apply_player_reflection_quality(&mut self, quality: ReflectionQuality) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_reflection_quality(renderer_reflection_quality(quality));
        }
    }

    /// Apply the player's render resolution. The renderer only records it; the
    /// next frame start rebuilds once if either extent changed, so this is safe
    /// before and after full init and on a boot-only renderer.
    ///
    /// A `None` renderer (pre-window boot, or suspended) is a no-op; resume
    /// replays full init, which re-applies the value from `PlayerOptions`.
    pub(crate) fn apply_player_render_resolution(&mut self, resolution: RenderResolution) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_render_resolution(renderer_render_resolution(resolution));
        }
    }

    /// Commit a mod's render profile to the renderer. Only the style moves:
    /// `set_bloom_render_profile` never touches the pass's `enabled` flag, so
    /// `POSTRETRO_BLOOM=0` and the dev-tools bloom toggle keep sole ownership
    /// of whether bloom runs at all.
    ///
    /// A `None` renderer (pre-window boot, or suspended — `suspended()` drops
    /// it) is a no-op rather than cached App state: resume replays splash frame
    /// one, where `run_deferred_mod_init` re-applies the committed profile onto
    /// the recreated `Renderer`.
    pub(crate) fn apply_mod_bloom_render_profile(&mut self, profile: ModRenderProfile) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_bloom_render_profile(renderer_bloom_profile(profile));
        }
    }

    /// Commit a mod's fluid reflection style (`render.reflections.style`) to
    /// the renderer, which retains it across a full-renderer rebuild and
    /// uploads it only when it changed. Called beside the bloom commit at boot
    /// and on every committed staged reload; a committed reload with no start
    /// script restores pixel, the default.
    ///
    /// A `None` renderer is a no-op for the same reason as the bloom profile:
    /// resume replays splash frame one, which re-applies the committed style.
    pub(crate) fn apply_mod_reflection_profile(&mut self, profile: ModRenderProfile) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer
                .set_fluid_reflection_style(renderer_reflection_style(profile.reflections.style));
        }
    }

    /// Commit a mod's specular style (`render.specular.style`) to the
    /// renderer, which keeps it in boot state across a full-renderer rebuild
    /// and writes it into every frame's forward and mover uniforms. Called
    /// beside the reflection commit at boot and on every committed staged
    /// reload; a committed reload with no start script restores pixel.
    ///
    /// A `None` renderer is a no-op for the bloom profile's reason: resume
    /// replays splash frame one, which re-applies the committed style.
    pub(crate) fn apply_mod_specular_style(&mut self, profile: ModRenderProfile) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_specular_style(renderer_specular_style(profile.specular.style));
        }
    }

    /// Commit a mod's ghost transparency (`render.ghosts`) to the renderer,
    /// which keeps it in boot state across a full-renderer rebuild. Called
    /// beside the bloom and reflection commits at boot and on every committed
    /// staged reload; a committed reload with no start script restores blend.
    ///
    /// A `None` renderer is a no-op for the bloom profile's reason: resume
    /// replays splash frame one, which re-applies the committed mode.
    pub(crate) fn apply_mod_ghost_transparency(&mut self, profile: ModRenderProfile) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_ghost_transparency(renderer_ghost_transparency(profile.ghosts));
        }
    }

    /// Commit a mod's sprite pixels to a metre (`render.particles`) to the
    /// renderer, which draws the grid, and to the particle collector, which
    /// sizes art and culls by it. Called beside the other style commits; a
    /// committed reload with no start script restores the default.
    ///
    /// The collector always takes it. A `None` renderer does not, for the
    /// bloom profile's reason: resume replays splash frame one.
    pub(crate) fn apply_mod_particle_profile(&mut self, profile: ModRenderProfile) {
        let pixels_per_meter = profile.particles.pixels_per_meter;
        self.presentation
            .particle_render
            .set_pixels_per_meter(pixels_per_meter);
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_sprite_pixels_per_meter(pixels_per_meter);
        }
    }
}

#[cfg(test)]
#[path = "render_profile_tests.rs"]
mod tests;
