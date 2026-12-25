//! Adapter-backed proof that the mirror cuts a cutout surface as the main view does.
//! See: context/lib/rendering_pipeline.md §7.3a

use super::frame_test_fixtures::{full_scale, magenta, select};
use crate::render::cutout_frame_test_fixtures::{
    CUTOUT, Worn, dump_pixels, install, pixel_at, plain, set_surface, texel_point, upright,
};
use crate::render::fluid_reflection_frame_test_fixtures::{
    FRAME, base_pool, base_view, capture_checked, green_probe, mirror, ssr_renderer,
};
use crate::render::fluid_surface_frame_test::look_draw;
use crate::render::glossy_overlay_frame_test_fixtures::FixtureFace;
use crate::render::glossy_overlay_room_frame_test_fixtures::RoomMaterial;
use glam::{UVec2, Vec2, Vec3};
use postretro_level_format::surface_class::TextureSurface;
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;
use postretro_render_data::material::Material;

/// The waterside fence: four upright strips, two of them open.
pub(super) const STRIPS: u32 = 4;
pub(super) const WATER_FENCE: RoomMaterial = RoomMaterial {
    size: STRIPS,
    albedo: |x, _| {
        if x.is_multiple_of(2) {
            [255, 0, 255, 255]
        } else {
            [255, 255, 0, 0]
        }
    },
    slot: |_, _| [0, 127, 0, 255],
    glow: None,
    material: Material::Default,
};

// The planar mirror redraws the level into its own depth, so it cuts what the
// main view cuts. The fence sits between two opaque buckets in the index
// buffer, where joining its depth run to either would fill the holes. The
// same fence classed opaque is the control.
#[test]
fn waterside_fence_reflects_with_its_holes() {
    let Some(mut renderer) = ssr_renderer() else {
        return;
    };
    // Bloom would spill the bars into the holes.
    renderer.full_mut().bloom.set_enabled(false);
    renderer.set_ambient_floor(1.0);
    renderer.set_reflection_quality(FluidReflectionQuality::VeryHigh);
    renderer.set_planar_preset_override(Some(full_scale()));
    // Pixel style reflects per texel of the pool's material, a metre here.
    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    let view = base_view();
    let wall = upright([-6.0, 6.0], [0.0, 4.0], 8.0, 0);
    let fence = upright([-1.6, 1.6], [0.0, 1.6], 4.0, 1);
    let post = upright([1.7, 2.1], [0.0, 1.6], 4.0, 2);
    let worn = [
        plain(|_, _| [30, 90, 30, 255]),
        Worn {
            material: WATER_FENCE,
            surface: CUTOUT,
            ..plain(|_, _| [0; 4])
        },
        plain(|_, _| [0, 0, 160, 255]),
    ];
    let mut frame = |faces: &[FixtureFace], surface| {
        install(
            &mut renderer,
            faces,
            &worn,
            Some(&green_probe(&[(0, 0)])),
            &[base_pool()],
        );
        set_surface(&mut renderer, 1, surface);
        renderer.set_fluid_surface_draws(&[look_draw(0, mirror())]);
        select(&mut renderer, view, 0.0);
        let before = renderer.planar_reflection_records();
        let pixels = capture_checked(&mut renderer, view);
        assert_eq!(renderer.planar_reflection_records(), before + 1);
        pixels
    };
    let open = frame(&[wall, post], CUTOUT);
    let cut = frame(&[wall, fence, post], CUTOUT);
    let solid = frame(&[wall, fence, post], TextureSurface::Opaque);

    for (label, pixels) in [("open", &open), ("cut", &cut), ("solid", &solid)] {
        dump_pixels(&format!("water-fence-{label}"), UVec2::splat(FRAME), pixels);
    }

    // The strip's middle, mirrored in the water at y = 0.
    let rgb = |pixels: &[u8], strip: u32| -> [u8; 3] {
        let at = texel_point(fence, STRIPS, Vec2::new(strip as f32 + 0.5, 2.0));
        let pixel = pixel_at(view, at * Vec3::new(1.0, -1.0, 1.0), FRAME);
        let at = ((pixel.y * FRAME + pixel.x) * 4) as usize;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    };
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2);
    eprintln!(
        "[CutoutFrame] water: strips {:?} cut, {:?} bare, {:?} solid",
        [0, 1, 2, 3].map(|strip| rgb(&cut, strip)),
        [0, 1, 2, 3].map(|strip| rgb(&open, strip)),
        [0, 1, 2, 3].map(|strip| rgb(&solid, strip))
    );
    for hole in [1, 3] {
        assert!(
            near(rgb(&cut, hole), rgb(&open, hole)),
            "strip {hole} shows the wall in the water: {:?}, {:?} without the fence",
            rgb(&cut, hole),
            rgb(&open, hole)
        );
        assert!(!near(rgb(&solid, hole), rgb(&open, hole)), "the control");
    }
    for bar in [0, 2] {
        assert!(magenta(rgb(&cut, bar)), "strip {bar}: {:?}", rgb(&cut, bar));
        assert!(!magenta(rgb(&open, bar)));
    }
    renderer.release_level_resources();
}
