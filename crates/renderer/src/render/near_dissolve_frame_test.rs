//! Adapter-backed proof of the near-camera dissolve through the production
//! capture recorder: a world mesh in front of the eye keeps exactly the
//! pixels the CPU twin keeps at its view depth, in both of the skinned
//! pass's colour forms, and leaves the scene behind untouched where it is cut.
//! See: context/lib/rendering_pipeline.md §9 (Near-camera dissolve)

use glam::{UVec2, Vec3};
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality::{High, Off};
use postretro_render_cpu::ghost_instance::SCREEN_DOOR_PIXELS;
use postretro_render_cpu::near_dissolve::{
    NEAR_DISSOLVE_GONE, NEAR_DISSOLVE_WHOLE, near_dissolve_cuts,
};

use super::Renderer;
use super::fluid_reflection_frame_test_fixtures::{View, pixels, view_from};
use super::ghost_depth_frame_test::install_skinned_model;
use super::glossy_floor_frame_test_fixtures::{
    FloorFrame, GLOSSY_BROAD_TINTED, floor_frame, install_room,
};
use super::glossy_overlay_frame_test_fixtures::{renderer, with_variant};
use super::glossy_overlay_guard_frame_test::{CHARACTER, character_at, character_quads};

/// Level, along +Z, so an upright quad sits at one view depth all over.
const EYE: Vec3 = Vec3::new(0.0, 1.0, 2.0);

fn level_view() -> View {
    view_from(EYE, EYE + Vec3::Z)
}

/// The scene's frame with the character `depth` metres ahead of the eye, or
/// without it. The overlay adds nothing, so colour is the opaque passes alone.
fn frame(renderer: &mut Renderer, depth: Option<f32>) -> FloorFrame {
    let character = depth.map(|depth| character_at(Vec3::new(EYE.x, 0.0, EYE.z + depth)));
    renderer.set_mesh_draws(character.as_slice());
    with_variant(renderer, "fs_test_zero", |renderer| {
        floor_frame(renderer, level_view())
    })
}

/// The depth at which `kept` of a tile's pixels survive, midway between the
/// two thresholds around it, so rounding cannot move the count.
fn depth_keeping(kept: u32) -> f32 {
    let share = kept as f32 / SCREEN_DOOR_PIXELS as f32;
    NEAR_DISSOLVE_GONE + (NEAR_DISSOLVE_WHOLE - NEAR_DISSOLVE_GONE) * share
}

#[test]
fn a_world_mesh_dissolves_by_view_depth_in_both_colour_forms() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    install_room(&mut renderer, GLOSSY_BROAD_TINTED);
    install_skinned_model(&mut renderer, CHARACTER, &character_quads());
    // Off draws the one-output form, High the highlight-free one.
    for tier in [Off, High] {
        renderer.set_reflection_quality(tier);
        let without = frame(&mut renderer, None);
        assert_eq!(without.floor.is_some(), tier == High);
        // The last depth is a touching enemy's chest, melee included.
        for depth in [
            0.105,
            depth_keeping(4),
            depth_keeping(8),
            depth_keeping(12),
            NEAR_DISSOLVE_WHOLE + 0.001,
            0.24,
        ] {
            let with = frame(&mut renderer, Some(depth));
            let drawn = |pixel: UVec2| with.colour(pixel) != without.colour(pixel);
            for pixel in pixels() {
                let kept = !near_dissolve_cuts(pixel.x, pixel.y, depth);
                assert_eq!(drawn(pixel), kept, "{tier:?}, depth {depth}, {pixel}");
                if tier == High && !kept {
                    assert_eq!(
                        with.highlight_free(pixel),
                        without.highlight_free(pixel),
                        "depth {depth}, {pixel}: the second target is cut too"
                    );
                }
            }
        }
    }
    renderer.release_level_resources();
}
