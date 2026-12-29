// GPU proofs for a glass mover's place in the sorted stage: it blends with the
// level's panes and water far then near from where it stands this frame.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.3a

use glam::{Mat4, Vec3};

use super::Renderer;
use super::cutout_frame_test_fixtures::{colour_gap, pixel_at, scene_texels, upright};
use super::fluid_reflection_frame_test_fixtures::{FRAME, view_from};
use super::gpu_test_harness::{NamedCase, named_cases};
use super::see_through_frame_test::glass_renderer;
use super::see_through_frame_test_fixtures::{
    GREEN, RED, Unit, YELLOW, assert_stack, install_scene, show, units,
};

/// An upright pane at `z`.
fn pane(x: [f32; 2], y: [f32; 2], z: f32, bucket: u32) -> Unit {
    Unit::Pane(upright(x, y, z, bucket))
}

/// An upright glass door at `z` when docked, `travel` from there now.
fn door(x: [f32; 2], y: [f32; 2], z: f32, travel: Vec3) -> Unit {
    Unit::Door(upright(x, y, z, RED), Mat4::from_translation(travel))
}

/// Every case, on one renderer: each installs the whole level it draws.
#[test]
fn a_glass_mover_blends_in_order_from_the_eye() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let cases: [NamedCase<Renderer>; 6] = named_cases![
        a_glass_door_and_a_pane_blend_far_then_near_docked_and_mid_travel,
        a_glass_door_and_water_blend_far_then_near_docked_and_mid_travel,
        a_glass_door_between_two_panes_and_over_water_draws_in_its_turn,
        a_short_door_sliding_across_a_long_pane_keeps_its_side_all_the_way,
        after_a_restart_a_glass_door_sorts_where_it_docks,
        a_level_without_the_glass_door_queues_none_of_its_units,
    ];
    for (name, case) in cases {
        eprintln!("case: {name}");
        case(&mut renderer);
        renderer.release_level_resources();
    }
}

// The last pose carries the door past the pane, so an order kept from where the
// door docks is the wrong one there.
fn a_glass_door_and_a_pane_blend_far_then_near_docked_and_mid_travel(renderer: &mut Renderer) {
    let middle = Vec3::new(0.0, 0.0, 4.5);
    let front = view_from(Vec3::ZERO, middle);
    let back = view_from(Vec3::new(0.0, 0.0, 9.0), middle);
    let fixed = pane([-1.5, 1.5], [-1.5, 1.5], 4.5, GREEN);
    for (label, travel, passed) in [
        ("docked", Vec3::ZERO, false),
        ("sliding", Vec3::new(0.7, 0.3, 0.0), false),
        ("passed", Vec3::new(0.2, 0.0, 1.0), true),
    ] {
        let door = door([-1.2, 1.2], [-1.2, 1.2], 4.0, travel);
        let scene = [door, fixed];
        let point = Vec3::new(0.1, 0.1, 4.0 + travel.z);
        for (from, view, seen_from_door) in [("front", front, !passed), ("back", back, passed)] {
            let stack = if seen_from_door { [1, 0] } else { [0, 1] };
            let label = format!("door-pane-{label}-{from}");
            assert_stack(renderer, &label, &scene, view, point, &stack);
        }
    }
}

// The door hangs over the water, then sinks through its surface: one mover, and
// the water draws under it, then over it.
fn a_glass_door_and_water_blend_far_then_near_docked_and_mid_travel(renderer: &mut Renderer) {
    let water = Unit::water_top([-4.0, 4.0], [0.5, 8.0], 0.0);
    let front = view_from(Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 0.5, 5.0));
    let back = view_from(Vec3::new(0.0, 2.0, 7.5), Vec3::new(0.0, 0.5, 3.0));
    let hung = |travel| door([-1.0, 1.0], [0.2, 1.5], 3.0, travel);
    let point = Vec3::new(0.1, 0.6, 3.0);
    for (label, travel) in [("docked", Vec3::ZERO), ("rising", Vec3::Y * 0.25)] {
        for (from, view) in [("front", front), ("back", back)] {
            assert_stack(
                renderer,
                &format!("door-water-{label}-{from}"),
                &[water, hung(travel)],
                view,
                point,
                &[0, 1],
            );
        }
    }
    assert_stack(
        renderer,
        "door-water-sunk",
        &[water, hung(Vec3::Y * -1.75)],
        front,
        Vec3::new(0.1, -0.5, 3.0),
        &[1, 0],
    );
}

// The stage records a mover's run between two of the level's own, so each run
// must bind its own groups again: one that kept its neighbour's would shade by
// another mover's pose or another level's lights.
fn a_glass_door_between_two_panes_and_over_water_draws_in_its_turn(renderer: &mut Renderer) {
    let far = pane([-1.5, 1.5], [-1.5, 1.5], 5.0, YELLOW);
    let door = door([-1.2, 1.2], [-1.2, 1.2], 3.8, Vec3::new(0.3, 0.0, 0.2));
    let near = pane([-1.0, 1.0], [-1.0, 1.0], 3.0, GREEN);
    let view = view_from(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0));
    let point = Vec3::new(0.1, 0.1, 4.0);
    let scene = [near, door, far];
    assert_stack(renderer, "door-between", &scene, view, point, &[2, 1, 0]);

    // Water between the door and the pane: a fluid run after a mover's.
    let water = Unit::water_near_side([-1.2, 1.2], [-1.2, 1.2], 3.5);
    let scene = [near, water, door];
    let label = "door-behind-water-and-pane";
    assert_stack(renderer, label, &scene, view, point, &[2, 1, 0]);
}

// Along the whole slide the short door is the nearer unit from its own side and
// the farther from the other, whichever end of the long pane it stands by: the
// eye is off to one end, so neither centres nor nearest points tell which.
fn a_short_door_sliding_across_a_long_pane_keeps_its_side_all_the_way(renderer: &mut Renderer) {
    let long = pane([-3.5, 3.5], [-1.0, 1.0], 4.0, GREEN);
    let front = view_from(Vec3::new(-1.5, 0.0, 0.0), Vec3::new(0.0, 0.0, 4.0));
    let back = view_from(Vec3::new(-1.5, 0.0, 8.0), Vec3::new(0.0, 0.0, 4.0));
    for step in 0..7 {
        let along = -1.8 + 0.6 * step as f32;
        let short = door([-0.5, 0.5], [-0.8, 0.8], 3.9, Vec3::X * along);
        let scene = [long, short];
        let point = Vec3::new(along, 0.1, 3.9);
        for (from, view, stack) in [("near", front, [0, 1]), ("far", back, [1, 0])] {
            let label = format!("slide-{step}-{from}");
            assert_stack(renderer, &label, &scene, view, point, &stack);
        }
    }
}

// A restart installs the same level again with its door docked. What the last
// run left, the door behind the pane, may show in no frame after it.
fn after_a_restart_a_glass_door_sorts_where_it_docks(renderer: &mut Renderer) {
    let view = view_from(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0));
    let fixed = pane([-1.5, 1.5], [-1.5, 1.5], 4.5, GREEN);
    let scene = |travel| [door([-1.2, 1.2], [-1.2, 1.2], 4.0, travel), fixed];
    let pixel = pixel_at(view, Vec3::new(0.1, 0.1, 4.0), FRAME);

    let docked = show(renderer, &scene(Vec3::ZERO), view);
    assert_eq!(units(renderer), 2, "one side of each");
    let passed = show(renderer, &scene(Vec3::Z), view);
    assert!(
        colour_gap(docked.at(pixel), passed.at(pixel)) > 0.03,
        "the two orders differ, or the next line proves nothing"
    );
    let again = show(renderer, &scene(Vec3::ZERO), view);
    assert!(again.texels == docked.texels, "the restart's first frame");
}

// A mover's unit is an index into its level's panes: one kept past the level
// would draw another mover's face or none.
fn a_level_without_the_glass_door_queues_none_of_its_units(renderer: &mut Renderer) {
    let view = view_from(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0));
    let empty = show(renderer, &[], view);
    let door = door([-1.2, 1.2], [-1.2, 1.2], 4.0, Vec3::X * 0.3);
    let shown = show(renderer, &[door], view);
    let pixel = pixel_at(view, Vec3::new(0.1, 0.1, 4.0), FRAME);
    assert!(colour_gap(shown.at(pixel), empty.at(pixel)) > 0.05);
    assert_eq!(units(renderer), 1);

    renderer.release_level_resources();
    install_scene(renderer, &[]);
    assert_eq!(units(renderer), 0, "nothing carries over an install");
    let before = renderer.full().sorted_stage.passes;
    let after = scene_texels(renderer, view);
    assert!(after.texels == empty.texels);
    assert_eq!(renderer.full().sorted_stage.passes, before);
}
