// A reload drawn on the dev player's body over every kind of locomotion: the legs,
// the locomotion state and the gun in the hand.
// See: context/lib/entity_model.md §7b · context/lib/rendering_pipeline.md §9

use postretro_entities::components::wieldable_state::WieldableState;
use postretro_model::anim::sample_clip_looped_modified;

use super::dev_body_test_fixtures::{AT_TICK, DevBody, Move, TICK, aiming_on_a_step};

const RELOAD_MS: u32 = 1500;
/// Long enough for every crossfade to finish.
const SETTLE_TICKS: u32 = 40;

/// Walk `body` through a stand and then `how`, reloading or not, and return the
/// animation clock at the end.
fn move_for(body: &mut DevBody, how: Move, reloading: bool) -> f64 {
    let mut now = 0.0;
    for tick in 0..SETTLE_TICKS {
        now += f64::from(TICK);
        body.walk(if tick < 5 { Move::Stand } else { how }, now);
        if reloading {
            let elapsed_ms = (tick + 1) * 1000 / 60;
            body.weapon_state(WieldableState::Reloading, RELOAD_MS, elapsed_ms);
        }
        body.present(false, AT_TICK);
    }
    now
}

#[test]
fn a_body_action_leaves_legs_and_locomotion_alone() {
    for (how, state) in [
        (Move::Run, "run_forward"),
        (Move::CrouchWalk, "crouch_forward"),
        (Move::StrafeBack, "run_backward"),
        (Move::Fall, "jump_loop"),
    ] {
        let mut plain = DevBody::new();
        let mut reloading = DevBody::new();
        let now = move_for(&mut plain, how, false);
        move_for(&mut reloading, how, true);

        // The wire carries `current_state`; the rest is what that state plays at.
        let (was, is) = (plain.animation(), reloading.animation());
        assert_eq!(was.current_state, state);
        assert_eq!(is, was, "{how:?}");
        assert_eq!(is.switches.get(), was.switches.get(), "{how:?}");
        assert!(is.action.clip.is_some());

        for inputs in [None, Some(aiming_on_a_step())] {
            plain.pose(inputs);
            reloading.pose(inputs);
            let (was, is) = (plain.draw(now), reloading.draw(now));
            assert_eq!(is[0].sample.primary, was[0].sample.primary, "{how:?}");
            assert_eq!(is[0].sample.fade, was[0].sample.fade, "{how:?}");
            let (was, is) = (plain.drawn_joints(&was[0]), reloading.drawn_joints(&is[0]));
            let legs = plain.model.pose_masks.lower_body;
            assert!(!legs.is_empty());
            for joint in legs.iter() {
                assert_eq!(is[joint], was[joint], "{how:?}: joint {joint}");
            }
            let hand = plain.joint("hand_l");
            assert!(
                !is[hand].abs_diff_eq(was[hand], 1.0e-2),
                "{how:?}: the reload moves the hand"
            );
        }
    }
}

#[test]
fn the_mount_stays_in_the_drawn_hand() {
    for how in [Move::Stand, Move::Run, Move::CrouchWalk, Move::Fall] {
        let mut body = DevBody::new();
        let now = move_for(&mut body, how, true);
        body.pose(Some(aiming_on_a_step()));
        let hand = body.joint("hand_r");

        let drawn = body.draw(now);
        assert_eq!(drawn.len(), 2, "the body, then its gun");
        assert!(drawn[0].sample.action.is_some());
        let hand_world = drawn[0].transform * body.drawn_joints(&drawn[0])[hand];
        assert!(
            drawn[1].transform.abs_diff_eq(hand_world, 1.0e-4),
            "{how:?}: gun {} in hand {hand_world}",
            drawn[1].transform
        );

        // It followed the reload there, not the base pose.
        let mut base = drawn[0].clone();
        base.sample.action = None;
        let base_hand = base.transform * body.drawn_joints(&base)[hand];
        assert!(!drawn[1].transform.abs_diff_eq(base_hand, 1.0e-2));
    }
}

/// With no action the draw is today's: the unlayered samplers' output to the bit.
#[test]
fn a_body_with_no_action_draws_exactly_as_before() {
    let mut body = DevBody::new();
    let now = move_for(&mut body, Move::Run, false);
    let inputs = aiming_on_a_step();
    body.pose(Some(inputs));
    let drawn = body.draw(now);
    let sample = drawn[0].sample;
    assert_eq!(sample.action, None);

    let model = &body.model;
    let mut direct = Vec::new();
    sample_clip_looped_modified(
        &model.clips[sample.primary.clip_index],
        &model.skeleton,
        sample.primary.time,
        sample.primary.loop_policy,
        &model.pose_stack,
        Some(&inputs),
        &mut direct,
    );
    let palette = postretro_renderer::sample_palette_for_test(model, &sample, Some(&inputs));
    assert_eq!(palette, direct);

    // An action naming a clip the model lacks is no action either.
    let mut reload = sample;
    body.weapon_state(WieldableState::Reloading, RELOAD_MS, 600);
    body.present(false, AT_TICK);
    reload.action = body.draw(now)[0].sample.action;
    let action = reload.action.as_mut().expect("the reload is drawn");
    action.clip.clip_index = body.model.clips.len();
    let palette = postretro_renderer::sample_palette_for_test(&body.model, &reload, Some(&inputs));
    assert_eq!(palette, direct);
}
