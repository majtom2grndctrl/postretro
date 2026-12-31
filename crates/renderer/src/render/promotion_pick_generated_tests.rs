// Generated frames for the slot pick, and the runs over them.
// See: context/lib/rendering_pipeline.md §4 (Dynamic direct), §7.3a (Pool rank)

use std::cell::{Cell, RefCell};

use glam::Vec3;
use postretro_level_format::alpha_lights::ALPHA_LIGHT_LEAF_UNASSIGNED;
use postretro_level_loader::LightType;
use postretro_lighting::NO_SHADOW_SLOT;
use postretro_render_cpu::mesh_instances::MirrorReach;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

use super::promotion_lifecycle::{PROMOTE_SECONDS, STICKY_SECONDS};
use super::promotion_pick::PromotionPick;
use super::promotion_pick_test_fixtures::{planned_instance, world_plan};
use super::promotion_pick_test_frame::*;
use super::renderer_lighting::shadow_candidate_is_promoted_baked;
use super::renderer_types::{
    MAX_ANIMATED_BAKED_LIGHTS, PromotedBakedLightState, PromotedShadowPoolKind,
};

/// One generated light: its role and type, where it is, and what it held.
type LightSeed = (
    (u8, bool, bool, bool),
    (f32, f32, f32),
    (bool, bool, u32, f32, f32),
    (bool, (u32, u32), f32),
);

fn light_seed() -> impl Strategy<Value = LightSeed> {
    (
        // Role, spot or point, a row left empty before its own, in no cell.
        (
            0u8..12,
            any::<bool>(),
            any::<bool>(),
            proptest::bool::weighted(0.1),
        ),
        // Distance, falloff range, influence radius over it.
        (
            -12.0f32..12.0,
            1.0f32..8.0,
            prop_oneof![Just(1.0f32), 0.2f32..1.5],
        ),
        // A held promotion: any, in the spot pool, its slot, weight, sticky time.
        (
            any::<bool>(),
            any::<bool>(),
            0u32..5,
            prop_oneof![Just(1.0f32), Just(0.05), 0.0f32..1.0],
            prop_oneof![Just(0.0f32), 0.0f32..STICKY_SECONDS],
        ),
        // Held as the mirror's, last frame's slot in each pool, brightness.
        (
            any::<bool>(),
            (prior_slot(), prior_slot()),
            prop_oneof![Just(1.0f32), Just(0.0), Just(0.01)],
        ),
    )
}

fn prior_slot() -> impl Strategy<Value = u32> {
    prop_oneof![Just(NO_SHADOW_SLOT), 0u32..5]
}

fn cells(most: usize) -> impl Strategy<Value = Cells> {
    proptest::collection::vec((-12.0f32..12.0, 0.5f32..6.0), 0..=most).prop_map(|cells| {
        cells
            .iter()
            .map(|&(at, size)| cell(at, at + size))
            .collect()
    })
}

fn pool() -> impl Strategy<Value = Pool> {
    (0usize..5, 0usize..4).prop_map(|(capacity, promoted_cap)| Pool {
        capacity,
        promoted_cap,
        prior: Vec::new(),
    })
}

fn frame() -> impl Strategy<Value = Frame> {
    let instances = proptest::option::of(proptest::collection::vec((-12.0f32..12.0, 0u8..3), 0..4));
    (
        proptest::collection::vec(light_seed(), 1..10),
        (cells(3), cells(2)),
        (instances, proptest::collection::vec(-12.0f32..12.0, 0..3)),
        (pool(), pool()),
        prop_oneof![Just(0.0f32), Just(FRAME), Just(0.25), Just(0.3)],
        // How much of each brightness list the bridge has sent.
        (0usize..10, 0usize..20),
    )
        .prop_map(
            |(seeds, (reach, mirror), (instances, movers), (spot, cube), frame_dt, sent)| {
                let mut frame = Frame::new();
                (frame.reach, frame.mirror) = (reach, mirror);
                (frame.spot, frame.cube) = (spot, cube);
                frame.frame_dt = frame_dt;
                frame.plan = instances.map(|instances| {
                    world_plan(
                        instances
                            .into_iter()
                            .map(|(at, mirror)| {
                                let mirror = match mirror {
                                    0 => MirrorReach::Hidden,
                                    1 => MirrorReach::AlsoMain,
                                    _ => MirrorReach::Only,
                                };
                                planned_instance(Vec3::new(at, 0.0, 0.0), mirror)
                            })
                            .collect(),
                    )
                });
                for at in movers {
                    frame.push_mover(at);
                }
                for seed in seeds {
                    push_seed(&mut frame, seed);
                }
                frame.effective_brightness.truncate(sent.0);
                frame.animated_window_brightness.truncate(sent.1);
                frame
            },
        )
}

fn push_seed(frame: &mut Frame, seed: LightSeed) {
    let (
        (role, is_spot, skips_row, in_no_cell),
        (distance, range, influence),
        (promoted, in_spot, slot, weight, sticky_remaining),
        (held, (prior_spot, prior_cube), brightness),
    ) = seed;
    // Held at full weight as the mirror's, a promotion stands in for one a held
    // level predicted.
    let predicted = held && weight == 1.0;
    let state = PromotedBakedLightState {
        weight,
        sticky_remaining,
        last_score: 1.0,
        ..holding(
            if in_spot {
                PromotedShadowPoolKind::Spot
            } else {
                PromotedShadowPoolKind::Cube
            },
            slot,
            weight,
        )
    };
    let state = PromotedBakedLightState {
        pool_kind: state.pool_kind.filter(|_| !predicted),
        ..state
    };
    let role = match role {
        0..4 => Role::Dynamic,
        4..7 => Role::Selected(frame.static_states.len() + usize::from(skips_row)),
        7..10 => Role::Animated(frame.animated_states.len() + usize::from(skips_row)),
        10 => Role::Animated(frame.animated_states.len().max(MAX_ANIMATED_BAKED_LIGHTS)),
        _ => Role::Plain,
    };
    let light_type = if is_spot {
        LightType::Spot
    } else {
        LightType::Point
    };
    let index = frame.push(role, light_type, distance, range);
    frame.influences[index].radius = range * influence;
    if in_no_cell {
        frame.lights[index].cell_index = ALPHA_LIGHT_LEAF_UNASSIGNED;
    }
    frame.held_mirror_only.push(held && !predicted);
    frame.spot.prior.push(prior_spot);
    frame.cube.prior.push(prior_cube);
    match role {
        Role::Dynamic => frame.effective_brightness.push(brightness),
        Role::Selected(row) if promoted => frame.static_states[row] = state,
        Role::Animated(row) => {
            frame.animated_window_brightness.resize(row + 1, brightness);
            if promoted {
                frame.animated_states[row] = state;
            }
        }
        Role::Selected(_) | Role::Plain => {}
    }
}

/// The same 20,000 frames every time.
fn runner() -> TestRunner {
    let config = Config {
        cases: 20_000,
        failure_persistence: None,
        ..Config::default()
    };
    let rng = TestRng::deterministic_rng(RngAlgorithm::ChaCha);
    TestRunner::new_with_rng(config, rng)
}

// Over generated frames the pick agrees with its steps in every slot, gate and
// promotion state. The counts show the frames reach the cases that matter.
#[test]
fn the_pick_agrees_with_its_steps_over_generated_frames() {
    let [promoted, mirrored, refused, released, predicted] = [const { Cell::new(0u32) }; 5];
    let pick = RefCell::new(PromotionPick::default());
    let bump = |count: &Cell<u32>, seen: bool| count.set(count.get() + u32::from(seen));
    runner()
        .run(&frame(), |frame| {
            let decided = frame.decided_over(&mut pick.borrow_mut());
            prop_assert_eq!(&decided, &frame.decided_in_steps());
            let count = frame.lights.len();
            let seated = |i: usize| {
                let holds =
                    |slots: &[u32]| slots.get(i).is_some_and(|&slot| slot != NO_SHADOW_SLOT);
                holds(&decided.spot) || holds(&decided.cube)
            };
            let baked = |i: usize| {
                shadow_candidate_is_promoted_baked(
                    &frame.selection_indices,
                    &frame.animated_baked_indices,
                    i,
                )
            };
            bump(&promoted, (0..count).any(|i| baked(i) && seated(i)));
            bump(
                &mirrored,
                (0..count).any(|i| decided.mirror_only[i] && seated(i)),
            );
            bump(
                &refused,
                (0..count).any(|i| baked(i) && decided.eligible[i] && !seated(i)),
            );
            let unseated = (0..count).any(|i| {
                let selected = frame.selection_indices[i].map(|row| &frame.static_states[row]);
                let gate_shut = !decided.eligible[i];
                gate_shut && seated(i) && selected.is_some_and(|state| state.is_unseated())
            });
            bump(&predicted, unseated);
            let mut drawn = frame.clone();
            drawn.draw();
            let mut left = drawn.static_states.iter().chain(&drawn.animated_states);
            prop_assert!(
                !left.any(|state| state.is_unseated()),
                "a drawn frame seats or resets"
            );
            let mut one_step_shorter = frame.clone();
            one_step_shorter.frame_dt = 0.0;
            bump(&released, one_step_shorter.pick().spot != decided.spot);
            Ok(())
        })
        .unwrap();
    for (case, count) in [
        ("a baked light seated", promoted),
        ("a mirror-only light seated", mirrored),
        ("a baked light refused by a full pool", refused),
        ("a fade's last step changing the slots", released),
        ("a predicted light seated past a shut gate", predicted),
    ] {
        assert!(count.get() > 200, "{case}: {} frames", count.get());
    }
}

// Over generated frames without a dynamic light or a mirror, a held level and
// a fresh one's first frame promote the same lights, and a first frame over the
// prediction changes none.
#[test]
fn a_prediction_agrees_with_the_first_frame_over_generated_frames() {
    let [spot, cube, contested] = [const { Cell::new(0u32) }; 3];
    runner()
        .run(&frame(), |mut fresh| {
            for (light, (selected, animated)) in fresh.lights.iter_mut().zip(
                fresh
                    .selection_indices
                    .iter()
                    .zip(&fresh.animated_baked_indices),
            ) {
                light.is_dynamic &= selected.is_some() || animated.is_some();
            }
            fresh.mirror.clear();
            fresh.held_mirror_only.clear();
            for states in [&mut fresh.static_states, &mut fresh.animated_states] {
                states.fill(PromotedBakedLightState::default());
            }
            (fresh.spot.prior, fresh.cube.prior) = Default::default();
            let mut held = fresh.clone();
            fresh.frame_dt = PROMOTE_SECONDS;
            let first_frame = fresh.draw();
            let lit = |weights: &[(f32, bool)]| -> Vec<f32> {
                weights.iter().map(|&(weight, _)| weight).collect()
            };
            for _ in 0..3 {
                held.predict(FRAME);
                prop_assert_eq!(lit(&held.weights()), lit(&first_frame));
                prop_assert!(held.weights().iter().all(|&(_, seated)| !seated));
            }
            held.frame_dt = PROMOTE_SECONDS;
            prop_assert_eq!(held.draw(), first_frame.clone());
            let seated = |slots: &[u32]| slots.iter().any(|&slot| slot != NO_SHADOW_SLOT);
            let bump = |count: &Cell<u32>, seen| count.set(count.get() + u32::from(seen));
            bump(&spot, seated(&held.spot.prior));
            bump(&cube, seated(&held.cube.prior));
            let eligible = held.pick().eligible.iter().filter(|&&open| open).count();
            let whole = first_frame.iter().filter(|(weight, _)| *weight == 1.0);
            bump(&contested, eligible > whole.count());
            Ok(())
        })
        .unwrap();
    for (case, count) in [
        ("a spot promoted", spot),
        ("a point light promoted", cube),
        ("a full pool", contested),
    ] {
        assert!(count.get() > 200, "{case}: {} frames", count.get());
    }
}
