//! Adapter-backed proof that a dropped view history leaves no trace: the next frame is a fresh
//! renderer's first.
//! See: context/lib/rendering_pipeline.md §7.8

use super::frame_light_tests::{FAR_CELL, capture_lit_at, promotable_renderer};
use super::frame_test_fixtures::select;
use crate::render::Renderer;
use crate::render::fluid_reflection_frame_test_fixtures::{View, view_from};
use glam::Vec3;
use postretro_render_cpu::fog_volume::FogVolume;

/// What a frame's view reaches: the promotable spot, and the fog volume.
#[derive(Debug, Clone, Copy)]
struct Reach {
    spot: bool,
    fog: bool,
}

/// The fog volume overlaps cell 0 alone.
const FOG_CELL_MASKS: [u32; 2] = [1, 0];

const NOTHING: Reach = Reach {
    spot: false,
    fog: false,
};
const SPOT: Reach = Reach {
    spot: true,
    fog: false,
};
const FOG: Reach = Reach {
    spot: false,
    fog: true,
};

/// The lit scene with a fog box standing between the camera and the panel.
fn fogged_renderer() -> Option<(Renderer, View)> {
    let (mut renderer, view) = promotable_renderer()?;
    let (min, max) = (Vec3::new(-1.5, 0.2, 3.0), Vec3::new(1.5, 2.6, 5.0));
    let half = (max - min) * 0.5;
    let fog = FogVolume {
        min: min.to_array(),
        density: 0.5,
        max_v: max.to_array(),
        edge_softness: 0.0,
        center: (min + half).to_array(),
        half_diag: half.length(),
        inv_half_ext: half.recip().to_array(),
        shape_mode: 0.0,
        tint: [1.0; 3],
        saturation: 1.0,
        radial_falloff: 0.0,
        glow: 1.0,
        plane_offset: 0,
        plane_count: 0,
        min_brightness: 0.5,
        light_range: 1.0,
        anisotropy: 0.0,
        ambient_scatter: 1.0,
    };
    renderer.install_fog_cell_masks_for_level(Some(FOG_CELL_MASKS.to_vec()));
    renderer.upload_fog_volumes(bytemuck::bytes_of(&fog), &[Vec::new()], 1);
    renderer.set_fog_aabbs(&[(min, max)]);
    Some((renderer, view))
}

fn draw(renderer: &mut Renderer, view: View, reach: Reach, time: f32) -> Vec<u8> {
    const FAR: &[(Vec3, Vec3)] = &[FAR_CELL];
    select(renderer, view, 0.0);
    let main_reach: &[(Vec3, Vec3)] = if reach.spot { &[] } else { FAR };
    let fog_cell = [u32::from(!reach.fog)];
    capture_lit_at(renderer, view, main_reach, &[], &fog_cell, time)
}

// Each row draws an earlier view, then another a quarter second later: inside
// the promotion's sticky hold and the fog's hysteresis window. The control
// draws the second view with the history kept, so a row whose history never
// shows cannot pass.
#[test]
fn drop_view_history_leaves_the_next_frame_a_fresh_renderers_first() {
    const EARLIER: f32 = 1.5;
    const LATER: f32 = 1.75;
    let moved = view_from(Vec3::new(0.6, 1.8, 0.4), Vec3::new(0.2, 0.7, 5.0));
    for (history, earlier, later) in [
        ("a held promotion", SPOT, NOTHING),
        ("fog in its hysteresis window", FOG, NOTHING),
        ("an update clock a promotion would ramp from", NOTHING, SPOT),
    ] {
        let Some((mut fresh, _)) = fogged_renderer() else {
            return;
        };
        // A fresh level ramps its first promotions too, unless told not to.
        fresh.drop_view_history();
        let first = draw(&mut fresh, moved, later, LATER);
        fresh.release_level_resources();

        let Some((mut renderer, view)) = fogged_renderer() else {
            return;
        };
        renderer.start_next_promotions_whole();
        draw(&mut renderer, view, earlier, EARLIER);
        let kept = draw(&mut renderer, moved, later, LATER);
        assert!(kept != first, "control: {history} shows in the next view");

        renderer.start_next_promotions_whole();
        draw(&mut renderer, view, earlier, EARLIER);
        renderer.drop_view_history();
        let dropped = draw(&mut renderer, moved, later, LATER);
        assert!(dropped == first, "{history} shows after the drop");
        renderer.release_level_resources();
    }
}

// A hidden volume's pixels can match without it, so this reads what the frame
// uploads.
#[test]
fn drop_view_history_uploads_no_fog_volume_the_next_view_hides() {
    let Some((mut renderer, view)) = fogged_renderer() else {
        return;
    };
    let active = |renderer: &Renderer| renderer.full().fog.active_count;
    draw(&mut renderer, view, FOG, 1.5);
    assert_eq!(active(&renderer), 1, "the first view reaches the volume");
    draw(&mut renderer, view, NOTHING, 1.5);
    assert_eq!(active(&renderer), 1, "control: the volume's window is open");
    renderer.drop_view_history();
    draw(&mut renderer, view, NOTHING, 1.5);
    assert_eq!(active(&renderer), 0, "the hidden volume uploads nothing");
    renderer.release_level_resources();
}

#[test]
fn drop_view_history_promotes_the_next_frames_light_whole() {
    let Some((mut renderer, view)) = fogged_renderer() else {
        return;
    };
    let weight = |renderer: &Renderer| renderer.level().promoted_static_weights[0];
    draw(&mut renderer, view, SPOT, 1.5);
    let ramping = weight(&renderer);
    assert!(
        ramping > 0.0 && ramping < 1.0,
        "control: the light is fading in ({ramping})"
    );
    renderer.drop_view_history();
    draw(&mut renderer, view, SPOT, 1.5);
    assert_eq!(weight(&renderer), 1.0);
    renderer.release_level_resources();
}
