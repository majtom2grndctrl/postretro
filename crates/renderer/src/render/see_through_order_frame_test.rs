// GPU proofs for the sorted stage's order: where glass and water share a
// pixel, the one nearer the eye there is blended over the other.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.3a

use glam::{Quat, Vec3};

use super::Renderer;
use super::cutout_frame_test_fixtures::{colour_gap, pixel_at, scene_texels, upright};
use super::fluid_reflection_frame_test_fixtures::{FRAME, view_from};
use super::glossy_overlay_frame_test_fixtures::{FixtureFace, renderer};
use super::see_through_frame_test_fixtures::{
    GREEN, RED, Unit, YELLOW, assert_stack, dump, install_scene, show, stacked,
};

/// The glass renderer: every surface shows its texture's colour.
fn glass_renderer() -> Option<Renderer> {
    let mut renderer = renderer()?;
    renderer.set_ambient_floor(1.0);
    Some(renderer)
}

/// An upright pane at `z`.
fn pane(x: [f32; 2], y: [f32; 2], z: f32, bucket: u32) -> Unit {
    Unit::Pane(upright(x, y, z, bucket))
}

/// An upright pane whose z grows by `lean` a metre of x, from `z` at x = 0.
fn leaning(x: [f32; 2], y: [f32; 2], z: f32, lean: f32, bucket: u32) -> Unit {
    let at = |x: f32, y: f32| [x, y, z + lean * x];
    Unit::Pane(FixtureFace {
        corners: [
            at(x[0], y[0]),
            at(x[1], y[0]),
            at(x[1], y[1]),
            at(x[0], y[1]),
        ],
        ..upright(x, y, z, bucket)
    })
}

#[test]
fn panes_in_line_blend_far_then_near_from_either_side() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let near = pane([-1.2, 1.2], [-1.2, 1.2], 4.0, RED);
    let far = pane([-1.5, 1.5], [-1.5, 1.5], 5.0, GREEN);
    let point = Vec3::new(0.1, 0.1, 4.0);
    let ahead = view_from(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0));
    let back = view_from(Vec3::new(0.0, 0.0, 9.0), Vec3::new(0.0, 0.0, 4.0));
    assert_stack(
        &mut renderer,
        "panes-front",
        &[near, far],
        ahead,
        point,
        &[1, 0],
    );
    assert_stack(
        &mut renderer,
        "panes-back",
        &[near, far],
        back,
        point,
        &[0, 1],
    );

    // A long pane beside the eye, its centre far off, with a short one behind.
    let long = pane([-1.0, 13.0], [-1.0, 1.0], 2.0, RED);
    let short = pane([-1.0, 1.0], [-1.0, 1.0], 3.0, GREEN);
    let point = Vec3::new(0.1, 0.1, 2.0);
    assert_stack(
        &mut renderer,
        "long-near",
        &[long, short],
        ahead,
        point,
        &[1, 0],
    );
    renderer.release_level_resources();
}

#[test]
fn a_pane_and_water_blend_far_then_near_from_either_side() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let water = Unit::water_top([-4.0, 4.0], [0.5, 8.0], 0.0);
    let ahead = view_from(Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 0.5, 5.0));
    let back = view_from(Vec3::new(0.0, 2.0, 7.5), Vec3::new(0.0, 0.5, 3.0));
    let over = pane([-1.0, 1.0], [0.2, 1.5], 3.0, RED);
    let point = Vec3::new(0.1, 0.5, 3.0);
    assert_stack(
        &mut renderer,
        "pane-over-water",
        &[water, over],
        ahead,
        point,
        &[0, 1],
    );
    assert_stack(
        &mut renderer,
        "pane-over-water-back",
        &[water, over],
        back,
        point,
        &[0, 1],
    );

    // From under water, up through its surface, the same pane is the far one.
    let below = view_from(Vec3::new(0.0, -2.0, 0.0), Vec3::new(0.0, 0.5, 3.0));
    assert_stack(
        &mut renderer,
        "pane-over-water-from-below",
        &[water, over],
        below,
        point,
        &[1, 0],
    );

    let under = pane([-1.0, 1.0], [-1.5, -0.2], 4.0, RED);
    let point = Vec3::new(0.1, -0.5, 4.0);
    assert_stack(
        &mut renderer,
        "water-over-pane",
        &[water, under],
        ahead,
        point,
        &[1, 0],
    );
    renderer.release_level_resources();
}

// A tank wall's outer face, the water's side flush against its inner one.
#[test]
fn water_flush_behind_a_pane_shows_through_it() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let side = Unit::water_near_side([-1.2, 1.2], [-1.2, 0.8], 4.0);
    let outer = pane([-1.2, 1.2], [-1.2, 1.2], 3.9, YELLOW);
    let view = view_from(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0));
    let point = Vec3::new(0.1, 0.1, 3.9);
    assert_stack(
        &mut renderer,
        "tank-side",
        &[side, outer],
        view,
        point,
        &[0, 1],
    );
    renderer.release_level_resources();
}

// The railing's foot is on the water's own level in the first case, where its
// lowest corners lie in the water's plane.
#[test]
fn a_railing_over_a_pool_draws_over_its_water() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let water = Unit::water_top([-4.0, 4.0], [0.5, 9.0], 0.0);
    let point = Vec3::new(0.1, 0.4, 4.0);
    for (foot, at) in [(0.0, "at-level"), (0.05, "clear")] {
        let railing = pane([-2.0, 2.0], [foot, 1.0], 4.0, RED);
        for (eye_z, from) in [(1.0, "over-the-pool"), (-1.5, "far-bank")] {
            let view = view_from(Vec3::new(0.0, 1.6, eye_z), Vec3::new(0.0, 0.3, 4.0));
            let label = format!("railing-{at}-{from}");
            assert_stack(
                &mut renderer,
                &label,
                &[water, railing],
                view,
                point,
                &[0, 1],
            );
        }
    }
    renderer.release_level_resources();
}

// No single depth per unit orders these: the water reaches from under the eye
// to past the railing, and the nearer pane is on either side of it.
#[test]
fn a_railing_across_a_pool_draws_over_water_with_a_nearer_pane_in_view() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = view_from(Vec3::new(0.0, 1.6, 2.0), Vec3::new(0.0, 0.0, 7.0));
    let water = Unit::water_top([-4.0, 1.0], [0.0, 12.0], 0.0);
    let railing = pane([-2.0, 3.0], [0.0, 1.0], 7.0, RED);
    let on_railing = Vec3::new(-1.0, 0.5, 7.0);

    // Hung under the water.
    let hung = pane([-1.5, 0.5], [-1.0, -0.1], 5.0, GREEN);
    let scene = [water, railing, hung];
    assert_stack(
        &mut renderer,
        "hung-railing",
        &scene,
        view,
        on_railing,
        &[0, 1],
    );
    let point = Vec3::new(0.1, -0.4, 5.0);
    assert_stack(&mut renderer, "hung-pane", &scene, view, point, &[2, 0]);

    // Beside the pool, crossing its level.
    let beside = pane([1.1, 2.5], [-0.1, 1.2], 5.0, GREEN);
    let scene = [water, railing, beside];
    assert_stack(
        &mut renderer,
        "beside-railing",
        &scene,
        view,
        on_railing,
        &[0, 1],
    );
    let point = Vec3::new(1.5, 1.0, 5.0);
    assert_stack(&mut renderer, "beside-pane", &scene, view, point, &[1, 2]);
    renderer.release_level_resources();
}

// The eye stands by the long pane, so its nearest point is much nearer than
// the short pane that covers its far end. Turned off the axes, every
// axis-aligned bound changes and the picture does not.
#[test]
fn a_short_pane_before_a_long_ones_end_draws_over_it_at_any_angle() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let long = pane([-6.0, 3.0], [-1.0, 1.0], 3.0, RED);
    let short = pane([0.0, 1.6], [-0.8, 0.8], 2.5, GREEN);
    // Each plane cuts the other pane's, but not where the other pane is: one
    // stands above the line where the planes meet, the other hangs below.
    let above = pane([-1.0, 1.0], [0.0, 1.0], 4.0, RED);
    let below = leaning([-1.0, 1.0], [-1.5, -0.1], 4.0, 1.0, GREEN);
    for (degrees, turned) in [(0.0_f32, "square"), (45.0, "turned")] {
        let turn = Quat::from_rotation_y(degrees.to_radians());
        let eye = Vec3::new(-5.0, 0.0, 0.0);
        let view = view_from(turn * eye, turn * Vec3::new(0.8, 0.0, 2.5));
        let scene = [long, short].map(|unit| unit.turned(turn));
        let point = turn * Vec3::new(0.8, 0.1, 2.5);
        assert_stack(
            &mut renderer,
            &format!("short-{turned}"),
            &scene,
            view,
            point,
            &[0, 1],
        );

        let view = view_from(turn * Vec3::Y * 3.0, turn * Vec3::new(0.0, 0.0, 4.5));
        let scene = [above, below].map(|unit| unit.turned(turn));
        let point = turn * Vec3::new(0.7, -0.3, 4.7);
        assert_stack(
            &mut renderer,
            &format!("crossing-{turned}"),
            &scene,
            view,
            point,
            &[1, 0],
        );
    }
    renderer.release_level_resources();
}

// Two faces in one plane have no nearer one: the wall's inner face draws over
// the water's side on every frame, wherever the eye moves.
#[test]
fn a_tank_wall_and_the_water_against_it_keep_one_order_as_the_eye_moves() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let top = Unit::water_top([-1.5, 1.5], [2.0, 5.0], 0.0);
    let side = Unit::water_far_side([-1.5, 1.5], [-1.5, 0.0], 5.0);
    let wall = pane([-1.5, 1.5], [-1.5, 0.3], 5.0, RED);
    let scene = [wall, top, side];
    let point = Vec3::new(0.2, -0.6, 5.0);
    for step in 0..6 {
        let along = step as f32 / 5.0;
        let eye = Vec3::new(-0.6, 1.5, 1.5).lerp(Vec3::new(0.6, 1.9, 3.0), along);
        let view = view_from(eye, Vec3::new(0.0, -0.6, 5.0));
        let label = format!("tank-{step}");
        assert_stack(&mut renderer, &label, &scene, view, point, &[2, 0, 1]);
    }
    renderer.release_level_resources();
}

/// Whether `pair[1]` draws over `pair[0]` at `point` of `scene`, which shows
/// one of the two orders there.
fn second_over(renderer: &mut Renderer, scene: &[Unit], pair: [usize; 2], point: Vec3) -> bool {
    let view = view_from(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0));
    let shown = show(renderer, scene, view).at(pixel_at(view, point, FRAME));
    let [first, second] = pair.map(|unit| scene[unit]);
    let over = stacked(renderer, &[first, second], view, point);
    let under = stacked(renderer, &[second, first], view, point);
    assert!(colour_gap(over, under) > 0.05, "{over} and {under} differ");
    let is_over = colour_gap(shown, over) < 0.01;
    assert!(
        is_over != (colour_gap(shown, under) < 0.01),
        "{shown} is one of {over} and {under}"
    );
    is_over
}

/// Assert `scene` draws the same through every frame of a still eye.
fn assert_still(renderer: &mut Renderer, scene: &[Unit], label: &str) {
    let view = view_from(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0));
    install_scene(renderer, scene);
    let first = scene_texels(renderer, view);
    for frame in 1..5 {
        let next = scene_texels(renderer, view);
        assert!(next.texels == first.texels, "{label}: frame {frame} moved");
    }
    dump(renderer, view, label);
}

// Neither draws over the other everywhere, so one order stands for the whole
// pair, on both sides of the cut and on every frame.
#[test]
fn panes_that_cut_through_each_other_keep_one_order_under_a_still_eye() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let scene = [
        pane([-1.0, 1.0], [-1.0, 1.0], 4.0, RED),
        leaning([-1.0, 1.0], [-0.9, 0.9], 4.0, 1.0, GREEN),
    ];
    let right = second_over(&mut renderer, &scene, [0, 1], Vec3::new(0.5, 0.1, 4.0));
    let left = second_over(&mut renderer, &scene, [0, 1], Vec3::new(-0.5, 0.1, 4.0));
    assert_eq!(right, left, "whole panes take turns");
    assert_still(&mut renderer, &scene, "cutting-panes");
    renderer.release_level_resources();
}

/// A strip from corner `from` to corner `to` of the triangle at z = 4 that
/// starts near and ends far, so each strip covers the last one's end.
fn ring_strip(from: Vec3, to: Vec3, bucket: u32) -> Unit {
    const HALF_WIDTH: f32 = 0.25;
    const OVERHANG: f32 = 0.3;
    let along = (to - from).normalize();
    let across = along.cross(Vec3::Z) * HALF_WIDTH;
    let (start, end) = (from - along * OVERHANG, to + along * OVERHANG);
    let (start, end) = (start - Vec3::Z * 0.3, end + Vec3::Z * 0.3);
    Unit::Pane(FixtureFace {
        corners: [start - across, end - across, end + across, start + across]
            .map(|corner| corner.to_array()),
        normal_oct: [32768; 2],
        bucket,
    })
}

#[test]
fn a_ring_of_panes_keeps_one_order_under_a_still_eye() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let corners = [90.0_f32, 210.0, 330.0].map(|degrees| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Vec3::new(1.3 * cos, 1.3 * sin, 4.0)
    });
    let scene = [
        ring_strip(corners[0], corners[1], RED),
        ring_strip(corners[1], corners[2], GREEN),
        ring_strip(corners[2], corners[0], YELLOW),
    ];
    // Strip i + 1 starts over strip i's end, all the way round, which no
    // order of three whole panes can show.
    let true_over = (0..3)
        .filter(|&i| {
            let next = (i + 1) % 3;
            second_over(&mut renderer, &scene, [i, next], corners[next])
        })
        .count();
    assert!((1..3).contains(&true_over), "{true_over} of 3 ends");
    assert_still(&mut renderer, &scene, "ring");
    renderer.release_level_resources();
}
