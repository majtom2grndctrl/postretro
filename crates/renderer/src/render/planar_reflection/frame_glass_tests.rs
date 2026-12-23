//! Adapter-backed proof that a pane is in none of water's reflections and
//! changes none of the passes that make them.
//! See: context/lib/rendering_pipeline.md §7.3a

use super::frame_test_fixtures::{full_scale, magenta, read_planar_layer, select};
use crate::render::cutout_frame_test_fixtures::{
    TRANSLUCENT, Worn, install, pixel_at, plain, upright,
};
use crate::render::fluid_reflection_frame_test_fixtures::{
    FRAME, base_pool, base_view, capture_checked, green_probe, mirror, read_reflection_target,
    ssr_renderer,
};
use crate::render::fluid_surface_frame_test::look_draw;
use crate::render::glossy_overlay_frame_test_fixtures::FixtureFace;
use crate::render::see_through_frame_test_fixtures::dump;
use glam::Vec3;
use postretro_level_format::surface_class::TextureSurface;
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;

// At the screen-space tier and the planar one alike, water shows the wall
// behind a pane standing in it, and its reflection targets hold the texels
// they hold with the pane gone, from the same passes and draws. The pane
// classed opaque is the control.
#[test]
fn a_pane_over_a_pool_changes_no_reflection() {
    for quality in [
        FluidReflectionQuality::High,
        FluidReflectionQuality::VeryHigh,
    ] {
        let Some(mut renderer) = ssr_renderer() else {
            return;
        };
        let planar = quality == FluidReflectionQuality::VeryHigh;
        renderer.set_ambient_floor(1.0);
        renderer.set_reflection_quality(quality);
        renderer.set_planar_preset_override(Some(full_scale()));
        // Pixel style reflects per texel of the pool's material, a metre here.
        renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
        let view = base_view();
        let wall = upright([-6.0, 6.0], [0.0, 4.0], 8.0, 0);
        let pane = upright([-1.6, 1.6], [0.05, 1.6], 4.0, 1);
        let mut frame = |faces: &[FixtureFace], surface, label: &str| {
            let worn = [
                plain(|_, _| [30, 90, 30, 255]),
                Worn {
                    surface,
                    ..plain(|_, _| [255, 0, 255, 200])
                },
            ];
            install(
                &mut renderer,
                faces,
                &worn,
                Some(&green_probe(&[(0, 0)])),
                &[base_pool()],
            );
            renderer.set_fluid_surface_draws(&[look_draw(0, mirror())]);
            if planar {
                select(&mut renderer, view, 0.0);
            }
            let records = |renderer: &crate::render::Renderer| {
                [
                    renderer.full().fluid_surface.reflection_pass_records(),
                    renderer.planar_reflection_records(),
                ]
            };
            let before = records(&renderer);
            renderer.full().fluid_surface.take_reflection_draws();
            let pixels = capture_checked(&mut renderer, view);
            let draws = renderer.full().fluid_surface.take_reflection_draws();
            let after = records(&renderer);
            let texels = if planar {
                read_planar_layer(&renderer).texels
            } else {
                read_reflection_target(&renderer).texels
            };
            dump(&mut renderer, view, &format!("{label}-{quality:?}"));
            let recorded = [after[0] - before[0], after[1] - before[1]];
            (pixels, recorded, texels, draws)
        };
        let open = frame(&[wall], TRANSLUCENT, "pool-open");
        let glass = frame(&[wall, pane], TRANSLUCENT, "pool-pane");
        let solid = frame(&[wall, pane], TextureSurface::Opaque, "pool-solid");

        assert_eq!(glass.1, open.1, "{quality:?}: passes recorded");
        assert_eq!(open.1[1], u32::from(planar), "{quality:?}: planar passes");
        assert!(open.1 != [0, 0], "{quality:?} reflects");
        assert_eq!(glass.3, open.3, "{quality:?}: draws recorded");
        let drawing: &[&str] = if planar {
            &["planar mask", "planar resolve"]
        } else {
            &["screen-space"]
        };
        for pass in drawing {
            assert!(
                open.3.iter().any(|(name, _)| name == pass),
                "{quality:?}: the {pass} pass draws: {:?}",
                open.3
            );
        }
        assert!(glass.2 == open.2, "{quality:?}: the reflection's texels");
        assert!(solid.2 != open.2, "{quality:?}: the opaque pane reflects");

        // The pane mirrored in the water, clear of the pane on screen.
        let rgb = |pixels: &[u8], x: f32, y: f32| -> [u8; 3] {
            let pixel = pixel_at(view, Vec3::new(x, -y, 4.0), FRAME);
            let at = ((pixel.y * FRAME + pixel.x) * 4) as usize;
            [pixels[at], pixels[at + 1], pixels[at + 2]]
        };
        for x in [-0.8, 0.0, 0.8] {
            for y in [0.5, 1.0] {
                assert_eq!(
                    rgb(&glass.0, x, y),
                    rgb(&open.0, x, y),
                    "{quality:?} ({x}, {y}) shows the wall"
                );
                assert!(!magenta(rgb(&open.0, x, y)));
                assert!(magenta(rgb(&solid.0, x, y)), "{quality:?} ({x}, {y})");
            }
        }
        // The pane itself still draws.
        let on_pane = |pixels: &[u8]| rgb(pixels, 0.0, -0.8);
        assert_ne!(on_pane(&glass.0), on_pane(&open.0));
        renderer.release_level_resources();
    }
}
