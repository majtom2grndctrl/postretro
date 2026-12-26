//! Adapter-backed proof that the mirror draws the live sky from its own eye.
//! See: context/lib/rendering_pipeline.md §7.3a, §7.3b

use super::frame_test_fixtures::{full_scale, mirror_camera, select};
use crate::render::Renderer;
use crate::render::fluid_reflection_frame_test_fixtures::{
    FRAME, View, base_view, mirror, read_back, ssr_renderer,
};
use crate::render::fluid_reflection_sums_frame_test_fixtures::frame_at;
use crate::render::fluid_surface_frame_test::look_draw;
use crate::render::sky_frame_test_fixtures::{Scene, SkyReference, worn};
use glam::{Mat4, UVec2, Vec3, Vec4};
use postretro_level_format::sky::SkySection;
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::sh_compose::f16_bits_to_f32;
use postretro_render_cpu::sky::test_fixtures::{MOMENTS, every_rule};

/// Still water between the sky faces, mirrored in full by the planar layer.
fn over_water(renderer: &mut Renderer, sky: &SkySection) {
    let scene = Scene {
        sky: Some(sky),
        water: true,
        ..Scene::default()
    };
    scene.install(renderer);
    renderer.set_fluid_surface_draws(&[look_draw(0, mirror())]);
    renderer.set_reflection_quality(FluidReflectionQuality::VeryHigh);
    renderer.set_planar_preset_override(Some(full_scale()));
}

/// What the mirror drew in the next frame through `view`: its colour's bytes,
/// and its depth, 0 or 1 where it holds nothing.
fn mirror_after(renderer: &mut Renderer, view: View, seconds: f32) -> (Vec<u8>, Vec<f32>) {
    select(renderer, view, 0.0);
    let before = renderer.planar_reflection_records();
    frame_at(renderer, view, seconds);
    assert_eq!(renderer.planar_reflection_records(), before + 1);
    let targets = renderer.full().planar_reflection.targets.as_ref();
    let targets = targets.expect("the mirror has targets");
    assert_eq!(targets.extent, (FRAME, FRAME));
    let colour = read_back(renderer, targets.color.texture(), 8, wgpu::TextureAspect::All);
    let depth = read_back(
        renderer,
        targets.depth.texture(),
        4,
        wgpu::TextureAspect::DepthOnly,
    );
    let depth = depth.as_chunks::<4>().0.iter();
    (colour, depth.map(|bytes| f32::from_le_bytes(*bytes)).collect())
}

/// The mirror's rays as [`View`] reads them: its eye, and its raster projection
/// with a plain depth row in place of the oblique one, which moves no ray.
fn mirror_view(view: View) -> View {
    let camera = mirror_camera(view, 0.0);
    let flip_x = Mat4::from_diagonal(Vec4::new(-1.0, 1.0, 1.0, 1.0));
    View {
        eye: camera.eye,
        view_proj: flip_x * camera.cull_vp,
    }
}

// The sky face's PNG is loud magenta and white here: drawn, it would be far
// from what the reference sees from under the water.
#[test]
fn the_mirror_draws_the_live_sky_from_its_own_eye() {
    let Some(mut renderer) = ssr_renderer() else {
        return;
    };
    let view = base_view();
    let under = mirror_view(view);
    // The sheet comes down toward the face the water shows, and away from it.
    for leans in [180.0, 0.0] {
        let sky = worn(every_rule(leans).level());
        over_water(&mut renderer, &sky);
        let mut reference = SkyReference::new(&sky);
        for (step, (moment, controls)) in MOMENTS.iter().enumerate() {
            renderer.set_sky_controls(controls);
            let seconds = step as f32 * 7.3;
            let (colour, depth) = mirror_after(&mut renderer, view, seconds);
            let frame = reference.frame(under.eye, seconds, controls);
            let texel = |pixel: UVec2| {
                let at = (pixel.y * FRAME + pixel.x) as usize;
                let drawn = depth[at] > 0.0 && depth[at] < 1.0;
                drawn.then(|| {
                    let bytes = &colour[at * 8..at * 8 + 6];
                    Vec3::from([0, 2, 4].map(|channel| {
                        f16_bits_to_f32(u16::from_le_bytes([bytes[channel], bytes[channel + 1]]))
                    }))
                })
            };
            let label = format!("{moment}, leaning to {leans}");
            let seen = reference.agrees(&frame, under, &label, texel);
            assert!(seen > FRAME * FRAME / 20, "{label}: {seen} mirrored pixels");
        }
    }
    renderer.release_level_resources();
}

#[test]
fn skipping_changes_no_byte_of_the_mirror() {
    let Some(mut renderer) = ssr_renderer() else {
        return;
    };
    let view = base_view();
    over_water(&mut renderer, &worn(every_rule(180.0).level()));
    for (step, (moment, controls)) in MOMENTS.iter().enumerate() {
        renderer.set_sky_controls(controls);
        let seconds = step as f32 * 11.7;
        renderer.set_sky_skipping(true);
        let skipped = mirror_after(&mut renderer, view, seconds);
        renderer.set_sky_skipping(false);
        let whole = mirror_after(&mut renderer, view, seconds);
        assert!(skipped == whole, "{moment}: the mirrors differ");
    }
    renderer.release_level_resources();
}
