// The slot pick as a pure function: named cases, a held level's prediction among them.
// See: context/lib/rendering_pipeline.md §4 (Dynamic direct), §7.3a (Pool rank)

use glam::Vec3;
use postretro_level_format::alpha_lights::ALPHA_LIGHT_LEAF_UNASSIGNED;
use postretro_level_loader::LightType;
use postretro_lighting::NO_SHADOW_SLOT;
use postretro_render_cpu::mesh_instances::MirrorReach;
use postretro_render_data::cone_frustum::Aabb;

use super::promotion_lifecycle::{DEMOTE_SECONDS, PROMOTE_SECONDS};
use super::promotion_pick::PromotionPick;
use super::promotion_pick_test_fixtures::{planned_instance, world_plan};
use super::promotion_pick_test_frame::*;
use super::renderer_types::PromotedShadowPoolKind;

// Each gate alone keeps a baked light out; with all open it takes a slot in
// its type's pool. A mesh and a mover each serve as the receiver.
#[test]
fn a_baked_light_takes_a_slot_only_with_every_gate_open() {
    for (light_type, role) in [
        (LightType::Spot, Role::Selected(0)),
        (LightType::Point, Role::Selected(0)),
        (LightType::Spot, Role::Animated(0)),
        (LightType::Point, Role::Animated(0)),
    ] {
        let mut open = Frame::new();
        open.push(role, light_type, 4.0, 3.0);
        open.reach = vec![cell(2.0, 6.0)];
        open.animated_window_brightness = vec![1.0];
        open.push_mover(5.0);
        let seated = |frame: &Frame| {
            let decided = frame.agreed();
            let (own, other) = match light_type {
                LightType::Spot => (decided.spot[0], decided.cube[0]),
                _ => (decided.cube[0], decided.spot[0]),
            };
            assert_eq!(other, NO_SHADOW_SLOT, "{role:?} {light_type:?}: wrong pool");
            own != NO_SHADOW_SLOT
        };
        assert!(seated(&open), "{role:?} {light_type:?}");

        let mut by_mesh = open.clone();
        by_mesh.movers.clear();
        by_mesh.plan = Some(world_plan(vec![planned_instance(
            Vec3::new(5.0, 0.0, 0.0),
            MirrorReach::Hidden,
        )]));
        assert!(seated(&by_mesh), "{role:?} {light_type:?}: a mesh receiver");

        let mut no_receiver = open.clone();
        no_receiver.movers.clear();
        no_receiver.push_mover(20.0);
        let mut out_of_reach = open.clone();
        out_of_reach.reach = vec![cell(20.0, 24.0)];
        let mut in_no_cell = open.clone();
        in_no_cell.lights[0].cell_index = ALPHA_LIGHT_LEAF_UNASSIGNED;
        for (closed, frame) in [
            ("receiver", no_receiver),
            ("reach", out_of_reach),
            ("cell", in_no_cell),
        ] {
            assert!(!seated(&frame), "{role:?} {light_type:?}: {closed}");
        }
        if matches!(role, Role::Animated(_)) {
            let mut dark = open.clone();
            dark.animated_window_brightness = vec![0.0];
            assert!(!seated(&dark), "{role:?} {light_type:?}: dark");
        }
    }
}

// A light whose fade ends within the frame gives its slot to a challenger on
// that frame; one with weight left keeps it, though it scores less.
#[test]
fn a_fade_that_ends_this_frame_frees_its_slot_for_this_frames_ranking() {
    for role in [Role::Selected(0), Role::Animated(0)] {
        let mut frame = Frame::new();
        let fading = frame.push(role, LightType::Spot, 30.0, 40.0);
        let challenger = frame.push(Role::Dynamic, LightType::Spot, 32.0, 40.0);
        // The fading light's receiver stays, but its reach is gone.
        frame.lights[fading].cell_index = ALPHA_LIGHT_LEAF_UNASSIGNED;
        frame.push_mover(30.0);
        frame.spot.capacity = 1;
        let weight = 0.5;
        let states = match role {
            Role::Animated(_) => &mut frame.animated_states,
            _ => &mut frame.static_states,
        };
        states[0] = holding(PromotedShadowPoolKind::Spot, 0, weight);

        let kept = frame.agreed();
        assert_eq!(kept.spot[fading], 0, "{role:?}");
        assert_eq!(kept.spot[challenger], NO_SHADOW_SLOT, "{role:?}");

        frame.frame_dt = weight * DEMOTE_SECONDS;
        let freed = frame.agreed();
        assert_eq!(freed.spot[fading], NO_SHADOW_SLOT, "{role:?}");
        assert_eq!(freed.spot[challenger], 0, "{role:?}");
    }
}

// The mirror's lights are eligible only through the mirror's cells, and take
// what the main view leaves.
#[test]
fn a_light_only_the_mirror_reaches_ranks_after_the_main_views() {
    let mut frame = Frame::new();
    let mirrored = frame.push(Role::Dynamic, LightType::Spot, 2.0, 1.0);
    let main = frame.push(Role::Dynamic, LightType::Spot, 20.0, 1.0);
    frame.reach = vec![cell(19.0, 21.0)];
    frame.mirror = vec![cell(1.0, 3.0)];
    frame.spot.capacity = 1;
    let decided = frame.agreed();
    assert_eq!(decided.mirror_only, [true, false]);
    assert_eq!(decided.spot[mirrored], NO_SHADOW_SLOT);
    assert_eq!(decided.spot[main], 0);

    frame.mirror.clear();
    assert_eq!(frame.agreed().eligible, [false, true]);
}

#[test]
fn without_a_cube_pool_no_point_light_is_assigned() {
    let mut frame = Frame::new();
    frame.push(Role::Dynamic, LightType::Point, 2.0, 4.0);
    assert_eq!(frame.agreed().cube, [0]);
    frame.cube.capacity = 0;
    let decided = frame.agreed();
    assert!(decided.cube.is_empty());
    assert_eq!(decided.eligible, [true]);
}

// A predicted light no gate passes on the first drawn frame takes a seat, keeps
// its weight while its sticky time runs, then fades. One the prediction missed
// starts whole, and one the pool refuses resets.
#[test]
fn a_first_drawn_frame_seats_what_a_held_level_predicted() {
    for role in [Role::Selected(0), Role::Animated(0)] {
        let mut frame = Frame::new();
        let predicted = frame.push(role, LightType::Spot, 4.0, 3.0);
        frame.animated_window_brightness = vec![1.0];
        frame.push_mover(4.0);
        frame.reach = vec![cell(2.0, 6.0)];
        frame.predict(FRAME);
        assert_eq!(frame.weights(), [(1.0, false)], "{role:?}");

        // The first camera reaches none of the cells it settled on.
        frame.reach = vec![cell(40.0, 44.0)];
        frame.frame_dt = PROMOTE_SECONDS;
        assert_eq!(frame.agreed().spot[predicted], 0);
        assert_eq!(frame.draw(), [(1.0, true)], "{role:?}: the first frame");
        frame.frame_dt = 0.1;
        let run: Vec<f32> = (0..6).map(|_| frame.draw()[0].0).collect();
        let whole = run.iter().take_while(|&&weight| weight == 1.0).count();
        assert!((2..=3).contains(&whole), "{role:?}: {run:?}");
        assert!(run[whole] > 0.5 && run[5] == 0.0, "{role:?}: {run:?}");
    }

    let mut frame = Frame::new();
    frame.push(Role::Selected(0), LightType::Spot, 4.0, 3.0);
    frame.push(Role::Selected(1), LightType::Spot, 8.0, 3.0);
    frame.push_mover(4.0);
    frame.predict(FRAME);
    assert_eq!(frame.weights(), [(1.0, false), (0.0, false)]);
    frame.push_mover(8.0);
    frame.frame_dt = PROMOTE_SECONDS;
    let mut refused = frame.clone();
    assert_eq!(frame.draw(), [(1.0, true), (1.0, true)], "the missed one");
    // A dynamic light far ahead of it holds the one slot.
    refused.push(Role::Dynamic, LightType::Spot, 0.5, 3.0);
    refused.spot.capacity = 1;
    assert_eq!(refused.draw(), [(0.0, false), (0.0, false)]);
}

// Held frames promote and drop a light whole, and hold it for its sticky time.
// One outranked, or an animated one with nothing left to light, drops at once.
#[test]
fn a_held_level_keeps_a_predicted_light_for_its_sticky_time() {
    let mut frame = Frame::new();
    frame.push(Role::Selected(0), LightType::Spot, 4.0, 3.0);
    frame.push(Role::Animated(0), LightType::Spot, 4.0, 3.0);
    frame.animated_window_brightness = vec![1.0];
    frame.push_mover(4.0);
    let dt = 0.1;
    frame.predict(dt);
    assert_eq!(frame.weights(), [(1.0, false); 2]);

    let mut dark = frame.clone();
    dark.reach = vec![cell(40.0, 44.0)];
    let mut held = 0;
    while dark.weights()[0].0 > 0.0 {
        dark.predict(dt);
        held += 1;
        assert!(
            dark.weights()
                .iter()
                .all(|&(weight, _)| [0.0, 1.0].contains(&weight))
        );
    }
    assert!((5..=6).contains(&held), "{held} frames of {dt} s");
    assert_eq!(dark.weights(), [(0.0, false); 2]);

    let mut alone = frame.clone();
    alone.movers.clear();
    alone.predict(dt);
    assert_eq!(alone.weights(), [(1.0, false), (0.0, false)]);

    let mut outranked = frame.clone();
    outranked.push(Role::Selected(1), LightType::Spot, 1.0, 5.0);
    outranked.spot.promoted_cap = 1;
    outranked.predict(dt);
    assert_eq!(
        outranked.weights(),
        [(0.0, false), (1.0, false), (0.0, false)]
    );
}

// Two lights an eye stands between would swap at every sway of it. A light that
// holds no slot yet keeps the margin of one that does.
#[test]
fn two_predicted_lights_of_like_score_do_not_take_turns() {
    let mut frame = Frame::new();
    frame.push(Role::Selected(0), LightType::Spot, 4.0, 3.0);
    frame.push(Role::Selected(1), LightType::Spot, 4.1, 3.0);
    frame.push_mover(4.0);
    frame.spot.promoted_cap = 1;
    frame.predict(FRAME);
    let chosen = frame.weights();
    assert_eq!(chosen, [(1.0, false), (0.0, false)]);
    for sway in 0..10 {
        let nearer = usize::from(sway % 2 == 0);
        frame.lights[nearer].origin[0] = 3.9;
        frame.lights[1 - nearer].origin[0] = 4.1;
        frame.predict(FRAME);
        assert_eq!(frame.weights(), chosen, "sway {sway}");
    }
    frame.lights[1].origin[0] = 3.0;
    frame.predict(FRAME);
    assert_eq!(frame.weights(), [(0.0, false), (1.0, false)]);
}

#[test]
fn a_warm_pick_allocates_nothing() {
    let mut frame = Frame::new();
    for at in 0..40 {
        let light_type = match at % 2 {
            0 => LightType::Spot,
            _ => LightType::Point,
        };
        let role = match at % 3 {
            0 => Role::Dynamic,
            1 => Role::Selected(frame.static_states.len()),
            _ => Role::Animated(frame.animated_states.len()),
        };
        frame.push(role, light_type, at as f32, 60.0);
    }
    frame.animated_window_brightness = vec![1.0; 40];
    let receivers = [Aabb {
        min: Vec3::ZERO,
        max: Vec3::ONE,
    }];
    let mut pick = PromotionPick::default();
    frame.pick_for(&receivers, &mut pick);
    let probe = postretro_sim::alloc_probe::AllocSnapshot::arm();
    frame.pick_for(&receivers, &mut pick);
    assert_eq!(probe.allocs_since(), 0);
}
