// GPU proofs that water and a glossy floor reflect a cutout sprite from the
// screen as they do the rest of the scene, and an additive one not at all.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.3a, §7.4

use glam::Vec3;
use postretro_foundation::ParticleBlend::{Additive, Cutout};
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;
use postretro_render_cpu::smoke::SpriteInstance;

use super::Renderer;
use super::cutout_sprite_frame_test::{CHIP_SIZE, frame_with_sprites, halves, register_chip};
use super::fluid_reflection_frame_test_fixtures::{
    View, back_wall, base_pool, base_view, green_probe, install_world_quads, mirror,
};
use super::fluid_surface_frame_test::look_draw;
use super::glossy_overlay_frame_test_fixtures::{floor_probe, floor_view, install_floor};
use super::see_through_frame_test::glass_renderer;

/// Assert that the surface at height 0 reflects a glowing chip at `at` as a
/// cutout and not as an additive sprite.
fn assert_reflects_the_cutout_alone(renderer: &mut Renderer, view: View, at: Vec3) {
    renderer.set_fluid_reflection_style(FluidReflectionStyle::Smooth);
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    register_chip(renderer, view, &[[230, 60, 20]]);
    let chip = [SpriteInstance {
        emissive: 8.0,
        ..SpriteInstance::plain(at, CHIP_SIZE)
    }];
    let mut frame =
        |blend, sprites: &[SpriteInstance]| frame_with_sprites(renderer, view, blend, sprites).0;
    let empty = frame(Cutout, &[]);
    let cutout = frame(Cutout, &chip);
    let additive = frame(Additive, &chip);

    // Where the surface shows each half's reflection, clear of the chip itself.
    let [art, cut] = halves(view, at * Vec3::new(1.0, -1.0, 1.0));
    let [reflected, past_the_cut] = [art, cut].map(|pixel| cutout.at(pixel).x - empty.at(pixel).x);
    assert!(reflected > 0.1, "the chip reflects: red rises {reflected}");
    assert!(
        past_the_cut.abs() < reflected * 0.25,
        "its cut half does not: {past_the_cut} beside {reflected}"
    );
    for pixel in [art, cut] {
        assert_eq!(additive.at(pixel), empty.at(pixel), "additive at {pixel}");
    }
    let [direct, _] = halves(view, at);
    assert!(additive.at(direct).x > empty.at(direct).x + 0.1, "it draws");
}

#[test]
fn water_reflects_a_cutout_sprite_from_the_screen_and_no_additive_one() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    install_world_quads(&mut renderer, &[back_wall()]);
    renderer.install_fluid_surfaces(&[base_pool()], Some(&green_probe(&[(0, 0)])));
    renderer.set_fluid_surface_draws(&[look_draw(0, mirror())]);
    assert_reflects_the_cutout_alone(&mut renderer, base_view(), Vec3::new(0.0, 0.85, 4.5));
    renderer.release_level_resources();
}

#[test]
fn glossy_floor_reflects_a_cutout_sprite_and_no_additive_one() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    install_floor(&mut renderer, &floor_probe(true));
    assert_reflects_the_cutout_alone(&mut renderer, floor_view(), Vec3::new(-1.2, 0.85, 5.0));
    renderer.release_level_resources();
}
