// How the mod's render profile and the player options reach each renderer, and
// the order every boot, reload and capture applies them in.
// See: context/lib/testing_guide.md

use super::*;
use postretro_render_cpu::render_extent::{Extent, RenderExtents, resolve_divisor};
use postretro_scripting_core::runtime::{
    ModBloomProfile, ModReflectionProfile, ModSpecularProfile,
};

/// Every Rust source under `dir`, walked so a new capture file is covered
/// without an edit.
fn capture_rust_sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("capture directory is readable") {
        let path = entry.expect("capture directory entry is readable").path();
        if path.is_dir() {
            capture_rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// The main-thread install's renderer stage with the free step it runs spliced
/// in at its call.
fn renderer_stage_source() -> String {
    use crate::startup::lifecycle::lifecycle_test_fixtures::{free_function_source, method_source};
    let source = include_str!("lifecycle_install.rs");
    let stage = method_source(source, "install_level_renderer_stage")
        .expect("the main-thread install's renderer stage exists");
    let step = free_function_source(source, "install_level_into_renderer")
        .expect("the renderer step both installs share exists");
    let call = "install_level_into_renderer(";
    assert_eq!(stage.matches(call).count(), 1);
    stage.replace(call, &format!("{step}\n{call}"))
}

fn authored(resolution: ModBloomResolution, pixelated: bool) -> ModRenderProfile {
    ModRenderProfile {
        bloom: ModBloomProfile {
            resolution,
            pixelated,
        },
        ..ModRenderProfile::default()
    }
}

// Drift guard both ways: the chokepoint's match is exhaustive over the
// authored styles, and walking the renderer's own `ALL` back through an
// exhaustive match makes a new renderer style a compile error here too.
#[test]
fn every_authored_reflection_style_maps_to_its_renderer_style() {
    for authored in ModReflectionStyle::ALL {
        let expected = match authored {
            ModReflectionStyle::Pixel => FluidReflectionStyle::Pixel,
            ModReflectionStyle::Smooth => FluidReflectionStyle::Smooth,
        };
        assert_eq!(renderer_reflection_style(authored), expected);
    }
    for renderer_style in FluidReflectionStyle::ALL {
        let authored = match renderer_style {
            FluidReflectionStyle::Pixel => ModReflectionStyle::Pixel,
            FluidReflectionStyle::Smooth => ModReflectionStyle::Smooth,
        };
        assert_eq!(renderer_reflection_style(authored), renderer_style);
    }
    // An omitted style draws what a renderer no manifest has spoken to
    // draws (frame capture's): pixel.
    assert_eq!(
        renderer_reflection_style(ModRenderProfile::default().reflections.style),
        FluidReflectionStyle::default(),
    );
    assert_eq!(FluidReflectionStyle::default(), FluidReflectionStyle::Pixel);
    let smooth = ModRenderProfile {
        reflections: ModReflectionProfile {
            style: ModReflectionStyle::Smooth,
        },
        ..ModRenderProfile::default()
    };
    assert_eq!(
        renderer_reflection_style(smooth.reflections.style),
        FluidReflectionStyle::Smooth
    );
}

// Renderer half: each authored specular style reaches the
// renderer's. Drift guard both ways: the chokepoint's match is exhaustive
// over the authored styles, and walking the renderer's own `ALL` back
// through an exhaustive match makes a new renderer style a compile error
// here too. An omitted style draws pixel, as a renderer no manifest has
// spoken to (frame capture's) does.
#[test]
fn every_authored_specular_style_maps_to_its_renderer_style() {
    for authored in ModSpecularStyle::ALL {
        let expected = match authored {
            ModSpecularStyle::Pixel => SpecularStyle::Pixel,
            ModSpecularStyle::Smooth => SpecularStyle::Smooth,
        };
        assert_eq!(renderer_specular_style(authored), expected);
    }
    for renderer_style in SpecularStyle::ALL {
        let authored = match renderer_style {
            SpecularStyle::Pixel => ModSpecularStyle::Pixel,
            SpecularStyle::Smooth => ModSpecularStyle::Smooth,
        };
        assert_eq!(renderer_specular_style(authored), renderer_style);
    }
    assert_eq!(
        renderer_specular_style(ModRenderProfile::default().specular.style),
        SpecularStyle::default(),
    );
    assert_eq!(SpecularStyle::default(), SpecularStyle::Pixel);
    let smooth = ModRenderProfile {
        specular: ModSpecularProfile {
            style: ModSpecularStyle::Smooth,
        },
        ..ModRenderProfile::default()
    };
    assert_eq!(
        renderer_specular_style(smooth.specular.style),
        SpecularStyle::Smooth
    );
}

// Dev half: content/dev's own start script, initialized as at
// boot, authors no specular style, so the dev mod draws pixel.
#[test]
fn content_dev_leaves_the_default_pixel_specular_style() {
    let dev = crate::startup::fluids_swim_surface_tests::dev_manifest();
    assert_eq!(dev.render.specular, ModSpecularProfile::default());
    assert_eq!(
        renderer_specular_style(dev.render.specular.style),
        SpecularStyle::Pixel
    );
}

// Drift guard both ways, as for the reflection style: the authored modes
// map exhaustively onto the renderer's, and an omitted mode draws what a
// renderer no manifest has spoken to draws (frame capture's): blend.
#[test]
fn every_authored_ghost_transparency_maps_to_its_renderer_mode() {
    for authored in ModGhostTransparency::ALL {
        let expected = match authored {
            ModGhostTransparency::Blend => GhostTransparency::Blend,
            ModGhostTransparency::Dither => GhostTransparency::Dither,
        };
        assert_eq!(renderer_ghost_transparency(authored), expected);
    }
    for renderer_mode in GhostTransparency::ALL {
        let authored = match renderer_mode {
            GhostTransparency::Blend => ModGhostTransparency::Blend,
            GhostTransparency::Dither => ModGhostTransparency::Dither,
        };
        assert_eq!(renderer_ghost_transparency(authored), renderer_mode);
    }
    assert_eq!(
        renderer_ghost_transparency(ModRenderProfile::default().ghosts),
        GhostTransparency::default(),
    );
    assert_eq!(GhostTransparency::default(), GhostTransparency::Blend);
}

// The grid a manifest that says nothing draws is the one a renderer and a
// collector no manifest has spoken to draw.
#[test]
fn an_omitted_particle_grid_is_the_renderers_default() {
    assert_eq!(
        ModRenderProfile::default().particles.pixels_per_meter,
        postretro_render_cpu::smoke::DEFAULT_PIXELS_PER_METER,
    );
}

// The style commits beside bloom at both points a mod's render profile
// lands: boot mod init and a committed staged reload. So do the specular
// style (capture half), the ghost transparency and the particle grid.
#[test]
fn the_mod_render_styles_commit_beside_bloom_at_boot_and_on_staged_reload() {
    let code_only = |source: &str| -> String {
        source
            .lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect::<String>()
            .split_whitespace()
            .collect()
    };
    let boot = code_only(include_str!("splash_lifecycle.rs"));
    assert!(boot.contains(
        "self.apply_mod_bloom_render_profile(committed_render_profile);\
         self.apply_mod_reflection_profile(committed_render_profile);\
         self.apply_mod_specular_style(committed_render_profile);\
         self.apply_mod_ghost_transparency(committed_render_profile);\
         self.apply_mod_particle_profile(committed_render_profile);"
    ));
    let reload = code_only(include_str!("staged_manifest_lifecycle.rs"));
    assert!(reload.contains(
        "self.apply_mod_bloom_render_profile(render_profile);\
         self.apply_mod_reflection_profile(render_profile);\
         self.apply_mod_specular_style(render_profile);\
         self.apply_mod_ghost_transparency(render_profile);\
         self.apply_mod_particle_profile(render_profile);"
    ));
    // Frame capture loads no manifest: it may set the style from its own
    // scene file, never from a mod's render profile.
    for capture in [
        include_str!("../capture/mod.rs"),
        include_str!("../capture/prepared.rs"),
        include_str!("../capture/receivers.rs"),
        include_str!("../capture/driver.rs"),
        include_str!("../capture/publish.rs"),
        include_str!("../capture/setup.rs"),
        include_str!("../capture/scene.rs"),
    ] {
        let code = code_only(capture);
        assert!(!code.contains("apply_mod_reflection_profile"));
        assert!(!code.contains("apply_mod_ghost_transparency"));
        assert!(!code.contains("apply_mod_particle_profile"));
        assert!(!code.contains("apply_mod_specular_style"));
        assert!(!code.contains("ModRenderProfile"));
        assert!(!code.contains("ModReflection"));
        assert!(!code.contains("ModSpecular"));
    }
    let setup = code_only(include_str!("../capture/setup.rs"));
    assert!(setup.contains(
        "ifletSome(style)=scene.reflection_style{\
         renderer.set_fluid_reflection_style(style.renderer());}"
    ));
    // Capture's specular style comes from its scene key alone, applied
    // once, and the renderer is never told it anywhere else in capture.
    assert!(setup.contains(
        "ifletSome(style)=scene.specular_style{\
         renderer.set_specular_style(style.renderer());}"
    ));
    let mut capture_files = Vec::new();
    capture_rust_sources(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/capture"),
        &mut capture_files,
    );
    // Test files drive the renderer directly on purpose.
    let setters: usize = capture_files
        .iter()
        .filter(|path| {
            !path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with("tests.rs"))
        })
        .map(|path| {
            code_only(&std::fs::read_to_string(path).expect("capture source reads"))
                .matches("set_specular_style(")
                .count()
        })
        .sum();
    assert_eq!(setters, 1, "capture sets the specular style in one place");
}

// A capture run draws the mod's own profile over every player option at its
// default, before a level installs, and lets only its runspec move the
// reflection tier. The machine's saved options never reach it.
#[test]
fn a_capture_run_draws_the_mod_profile_over_default_player_options() {
    let code_only = |source: &str| -> String {
        source
            .lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect::<String>()
            .split_whitespace()
            .collect()
    };
    let options = code_only(include_str!(
        "../observability/capture_run/render_options.rs"
    ));
    for call in [
        "renderer_spot_shadow_map_resolution(ShadowQuality::default(),)",
        "renderer_fog_step_size(FogQuality::default())",
        "renderer_surface_depth_tier(SurfaceDepthQuality::default())",
        "casts:particle_collision_casts(ParticleQuality::default()),viewpoint:None,",
        "capture.reflection_quality.map_or(\
         renderer_reflection_quality(ReflectionQuality::default()),\
         |quality|quality.renderer(),)",
        "renderer.set_bloom_render_profile(renderer_bloom_profile(profile));",
        "renderer.set_fluid_reflection_style(renderer_reflection_style(reflections.style));",
        "renderer.set_specular_style(renderer_specular_style(specular.style));",
        "renderer.set_ghost_transparency(renderer_ghost_transparency(ghosts));",
        "renderer.set_sprite_pixels_per_meter(particles.pixels_per_meter);",
        "sprites.set_pixels_per_meter(particles.pixels_per_meter);",
    ] {
        assert!(options.contains(call), "`{call}`");
    }

    let install = code_only(include_str!("../observability/capture_run/install.rs"));
    let at = |call: &str| {
        install
            .find(call)
            .unwrap_or_else(|| panic!("the install calls `{call}`"))
    };
    let applied = at("render_options::apply(");
    assert!(at("Renderer::new_offscreen(") < applied);
    assert!(applied < at("install_planar_candidates("));
    assert!(applied < at("install_level_into_renderer(&mutrenderer"));

    let mut sources = Vec::new();
    capture_rust_sources(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/observability"),
        &mut sources,
    );
    assert!(!sources.is_empty(), "headless sources were found");
    for path in sources {
        let source = std::fs::read_to_string(&path).expect("headless source reads");
        for saved in [
            "PlayerOptions",
            "player_options",
            "BootOptions",
            "apply_player_",
        ] {
            assert!(
                !code_only(&source).contains(saved),
                "{} reaches the saved options through `{saved}`",
                path.display()
            );
        }
    }
}

// The switch reaches the renderer before full init builds its placeholder
// material, before each install packs its textures, and live from the
// options bridge.
#[test]
fn the_surface_depth_tier_is_applied_before_full_init_and_each_texture_install() {
    let full_init = include_str!("splash_lifecycle.rs")
        .split("fn finish_renderer_full_init(")
        .nth(1)
        .expect("finish_renderer_full_init exists");
    let install = renderer_stage_source();
    let options_menu = include_str!("../app/options_menu.rs");
    let applied = |source: &str, before: &str| {
        let apply = source.find("self.apply_player_surface_depth_quality(");
        let build = source.find(before).expect("the build step exists");
        apply.is_some_and(|apply| apply < build)
    };
    assert!(applied(full_init, ".ensure_full_ready()"));
    assert!(applied(&install, "renderer.install_textures("));
    assert!(
        options_menu.contains("self.apply_player_surface_depth_quality(quality);"),
        "an accepted menu change applies live"
    );
}

// The kept tier reaches the renderer before anything sizes a reflection
// target from it: before full init builds, before each level's fluid
// install, and live from the options bridge. Frame capture reads no
// player options: it draws at the renderer's default tier (high) unless
// its own scene file names one.
#[test]
fn the_reflection_tier_is_applied_before_full_init_and_each_fluid_install() {
    let splash = include_str!("splash_lifecycle.rs")
        .split_once("#[cfg(test)]\nmod tests")
        .expect("splash_lifecycle test module marker remains present")
        .0;
    let full_init = splash
        .split("fn finish_renderer_full_init(")
        .nth(1)
        .expect("finish_renderer_full_init exists");
    let apply = full_init
        .find("self.apply_player_reflection_quality(reflection_quality);")
        .expect("full init applies the saved reflection tier");
    let full_ready = full_init
        .find(".ensure_full_ready()")
        .expect("full init calls ensure_full_ready");
    assert!(apply < full_ready, "applied before full init builds");

    let install = renderer_stage_source();
    let apply = install
        .find("self.apply_player_reflection_quality(reflection_quality);")
        .expect("level install re-applies the kept reflection tier");
    let fluid = install
        .find("renderer.install_fluid_surfaces_in_mode(")
        .expect("level install installs fluid surfaces");
    assert!(
        apply < fluid,
        "applied before the fluid install sizes the target"
    );
    assert_eq!(
        install.matches("apply_player_reflection_quality").count(),
        1,
        "once per install"
    );
    // A level load's commit applies no tier: its set was built at the
    // dispatch snapshot's, and a change on the commit frame applies
    // after the commit (pin P17).
    let commit = crate::startup::lifecycle::lifecycle_test_fixtures::commit_stage_source();
    assert!(commit.contains("renderer.publish_level_set("));
    for tier in [
        "apply_player_reflection_quality",
        "apply_player_surface_depth_quality",
        "configure_player_shadow_quality",
    ] {
        assert!(!commit.contains(tier), "the commit applies no {tier}");
    }

    assert!(
        include_str!("../app/options_menu.rs")
            .contains("self.apply_player_reflection_quality(quality);"),
        "an accepted menu change applies live"
    );

    let mut capture_files = Vec::new();
    capture_rust_sources(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/capture"),
        &mut capture_files,
    );
    assert!(!capture_files.is_empty(), "capture sources were found");
    for path in capture_files {
        let capture = std::fs::read_to_string(&path).expect("capture source is readable");
        for player in [
            "PlayerOptions",
            "player_options",
            "apply_player_",
            "options::",
        ] {
            assert!(
                !capture.contains(player),
                "{} reaches player options through `{player}`: capture reads its own \
                 scene file, never the player's settings",
                path.display()
            );
        }
    }
    // The tier capture sets comes from its scene file alone.
    let setup = include_str!("../capture/setup.rs");
    let code: String = setup.split_whitespace().collect();
    assert_eq!(code.matches("set_reflection_quality(").count(), 1);
    assert!(code.contains(
        "ifletSome(quality)=scene.reflection_quality{\
         renderer.set_reflection_quality(quality.renderer());}"
    ));
}

#[test]
fn each_authored_resolution_maps_to_its_renderer_resolution() {
    for (authored_resolution, expected) in [
        (ModBloomResolution::Half, BloomResolution::Half),
        (ModBloomResolution::Quarter, BloomResolution::Quarter),
        (ModBloomResolution::Eighth, BloomResolution::Eighth),
    ] {
        assert_eq!(
            renderer_bloom_profile(authored(authored_resolution, false)).resolution,
            expected,
            "authored {authored_resolution:?} must select the matching renderer resolution",
        );
    }
}

#[test]
fn omitted_configuration_maps_to_the_renderer_default_profile() {
    // Spec invariant: a manifest with no `render` block renders exactly like
    // the pre-profile engine (half resolution, smooth).
    assert_eq!(
        renderer_bloom_profile(ModRenderProfile::default()),
        BloomRenderProfile::default(),
    );
}

#[test]
fn pixelated_flag_carries_through_to_the_renderer_profile() {
    assert!(renderer_bloom_profile(authored(ModBloomResolution::Quarter, true)).pixelated);
    assert!(!renderer_bloom_profile(authored(ModBloomResolution::Quarter, false)).pixelated);
}

#[test]
fn shadow_quality_maps_to_spot_resolution() {
    assert_eq!(renderer_spot_shadow_map_resolution(ShadowQuality::Low), 512);
    assert_eq!(
        renderer_spot_shadow_map_resolution(ShadowQuality::Medium),
        768
    );
    assert_eq!(
        renderer_spot_shadow_map_resolution(ShadowQuality::High),
        1024
    );
}

#[test]
fn particle_quality_maps_to_the_casts_of_one_frame() {
    for (quality, casts) in [
        (ParticleQuality::Low, 200),
        (ParticleQuality::Medium, 400),
        (ParticleQuality::High, 750),
    ] {
        assert_eq!(particle_collision_casts(quality), casts, "{quality:?}");
    }
}

#[test]
fn fog_quality_maps_to_ray_march_step_size() {
    const EPSILON: f32 = 1e-6;
    for (quality, expected) in [
        (FogQuality::Low, 1.0),
        (FogQuality::Medium, 0.5),
        (FogQuality::High, 0.25),
    ] {
        assert!(
            (renderer_fog_step_size(quality) - expected).abs() < EPSILON,
            "{quality:?} fog quality must map to step size {expected}"
        );
    }
}

// The reach the owner chose, and the feature ships on.
#[test]
fn every_surface_depth_state_maps_to_its_reach() {
    assert_eq!(SurfaceDepthQuality::default(), SurfaceDepthQuality::On);
    assert_eq!(
        renderer_surface_depth_tier(SurfaceDepthQuality::Off).quality,
        RendererSurfaceDepthQuality::Off
    );
    assert_eq!(
        renderer_surface_depth_tier(SurfaceDepthQuality::On),
        SurfaceDepthTier {
            quality: RendererSurfaceDepthQuality::On,
            range: 10.0,
        }
    );
}

#[test]
fn every_reflection_tier_maps_to_its_renderer_tier() {
    for (persisted, expected) in [
        (ReflectionQuality::Off, FluidReflectionQuality::Off),
        (ReflectionQuality::Low, FluidReflectionQuality::Low),
        (ReflectionQuality::Medium, FluidReflectionQuality::Medium),
        (ReflectionQuality::High, FluidReflectionQuality::High),
        (
            ReflectionQuality::VeryHigh,
            FluidReflectionQuality::VeryHigh,
        ),
        (ReflectionQuality::Ultra, FluidReflectionQuality::Ultra),
    ] {
        assert_eq!(renderer_reflection_quality(persisted), expected);
    }
    // Drift guard both ways: walk the renderer's own `ALL` back to the
    // persisted enum through an exhaustive match (no `_` arm), so a tier
    // added to either side without the other fails to compile here.
    for renderer_tier in FluidReflectionQuality::ALL {
        let persisted = match renderer_tier {
            FluidReflectionQuality::Off => ReflectionQuality::Off,
            FluidReflectionQuality::Low => ReflectionQuality::Low,
            FluidReflectionQuality::Medium => ReflectionQuality::Medium,
            FluidReflectionQuality::High => ReflectionQuality::High,
            FluidReflectionQuality::VeryHigh => ReflectionQuality::VeryHigh,
            FluidReflectionQuality::Ultra => ReflectionQuality::Ultra,
        };
        assert_eq!(renderer_reflection_quality(persisted), renderer_tier);
    }
}

#[test]
fn reflection_quality_defaults_to_high_on_both_sides() {
    // A player who never opens the menu draws what a renderer no option
    // has spoken to draws (frame capture's, absent a scene tier): high,
    // below very high and ultra.
    assert_eq!(
        renderer_reflection_quality(ReflectionQuality::default()),
        FluidReflectionQuality::High,
    );
    assert_eq!(
        FluidReflectionQuality::default(),
        FluidReflectionQuality::High,
    );
}

#[test]
fn every_render_resolution_maps_to_its_renderer_policy() {
    // Drift guard: each persisted value is walked through an exhaustive
    // match (no `_` arm), so a new value fails to compile here until it
    // names its expected policy.
    for resolution in [
        RenderResolution::Auto,
        RenderResolution::Native,
        RenderResolution::Half,
        RenderResolution::Third,
        RenderResolution::Quarter,
    ] {
        let expected = match resolution {
            RenderResolution::Auto => RenderResolutionPolicy::Auto {
                max_scene_rows: 1440,
            },
            RenderResolution::Native => RenderResolutionPolicy::Fixed { divisor: 1 },
            RenderResolution::Half => RenderResolutionPolicy::Fixed { divisor: 2 },
            RenderResolution::Third => RenderResolutionPolicy::Fixed { divisor: 3 },
            RenderResolution::Quarter => RenderResolutionPolicy::Fixed { divisor: 4 },
        };
        assert_eq!(
            renderer_render_resolution(resolution),
            expected,
            "{resolution:?} must map to {expected:?}",
        );
    }
}

#[test]
fn auto_render_resolution_resolves_the_brief_divisor_table() {
    // (scale factor, surface height) → divisor, through the chokepoint and
    // the renderer's own resolver, with the real row cap. Width is
    // irrelevant to Auto.
    for (scale, height, expected) in [
        (1.0, 1080, 1),
        (1.0, 1440, 1),
        (1.0, 2160, 2),
        (1.25, 1080, 1),
        (1.5, 2160, 2),
        (2.0, 1440, 2),
        (2.0, 1920, 2),
        (2.0, 2880, 2),
        (3.0, 2160, 3),
        (0.5, 720, 1),
        (1.0, 1441, 2),
        (1.0, 1600, 2),
        (2.0, 2881, 3),
    ] {
        let divisor = resolve_divisor(
            renderer_render_resolution(RenderResolution::Auto),
            scale,
            Extent {
                width: 1920,
                height,
            },
        );
        assert_eq!(
            divisor, expected,
            "Auto at scale {scale}, {height} rows must pick divisor {expected}",
        );
    }
}

#[test]
fn auto_render_resolution_keeps_one_x_surfaces_up_to_the_cap_native() {
    // No-regression row: a 1× display up to 1440 rows renders the scene at
    // the surface extent.
    for (width, height) in [(2560, 1440), (1920, 1080), (1280, 720)] {
        let surface = Extent { width, height };
        let extents = RenderExtents::derive(
            surface,
            1.0,
            renderer_render_resolution(RenderResolution::Auto),
        );
        assert_eq!(extents.divisor, 1, "{width}×{height} at 1× stays native");
        assert_eq!(
            extents.scene, surface,
            "{width}×{height} at 1× stays native"
        );
    }
}

#[test]
fn default_quality_tiers_preserve_high_shadows_and_medium_fog() {
    assert_eq!(
        renderer_spot_shadow_map_resolution(ShadowQuality::default()),
        1024
    );
    assert!((renderer_fog_step_size(FogQuality::default()) - 0.5).abs() < 1e-6);
}
