// Tests: the switch weight, through the whole layer, over switches the sim
// runs itself.

use super::super::motion_test_fixtures::*;
use super::*;

fn last(frames: &[Shown]) -> Shown {
    *frames.last().unwrap()
}

/// Press `slot` and present `ticks` ticks from there.
fn press(rig: &mut Rig, slot: usize, ticks: u32, alphas: &[f32]) -> Vec<Shown> {
    let mut frames = rig.play(Some(slot), alphas);
    frames.extend(rig.play_for(ticks - 1, alphas));
    frames
}

/// Assert `frames` only fall from `from`, over a tenth of a second and no more.
fn assert_releases(from: Shown, frames: &[Shown], label: &str) {
    assert!(from.weight > 0.1, "{label}: something to release");
    assert_no_step(from, frames, &[MIN_RELEASE_S / from.weight], label);
    for pair in frames.windows(2) {
        assert!(pair[1].weight <= pair[0].weight, "{label}: {pair:?}");
    }
    for frame in frames {
        let elapsed = frame.at_s - from.at_s;
        if elapsed < MIN_RELEASE_S * 0.9 {
            assert!(frame.weight > 0.0, "{label}: still falling at {elapsed} s");
        } else if elapsed > MIN_RELEASE_S + 1.0e-4 {
            assert_eq!(frame.weight, 0.0, "{label}: at rest by {elapsed} s");
        }
    }
    assert_eq!(last(frames).weight, 0.0, "{label}");
}

#[test]
fn switch_weight_rises_and_falls_and_ends_at_zero_without_release() {
    // Whole ticks and not, with one frame a tick at any point in it, or three.
    let patterns: Vec<&[f32]> = LOCKED_ALPHAS
        .iter()
        .map(std::slice::from_ref)
        .chain([TICK_FRAMES.as_slice()])
        .collect();
    for (lower_ms, raise_ms) in [(150, 200), (137, 233), (200, 17), (120, 5)] {
        for &alphas in &patterns {
            let label = format!("{lower_ms}/{raise_ms} ms at {alphas:?}");
            let mut rig = Rig::new(&[weapon(lower_ms, raise_ms); 2]);
            for frame in rig.play_for(5, alphas) {
                assert_eq!(frame.weight, 0.0, "{label}: idle");
            }

            let (mut peak, mut raised_from, mut expired) = (0.0_f32, None, false);
            for tick in 0..60 {
                let frames = rig.play((tick == 0).then_some(1), alphas);
                if rig.active_slot() == 0 {
                    for frame in frames {
                        assert!(frame.weight >= peak, "{label}: a lower rises");
                        peak = frame.weight;
                    }
                    continue;
                }
                let raising = rig.hand().unwrap().equip.is_some();
                if raising && raised_from.is_none() {
                    raised_from = Some(frames[0].weight);
                }
                expired |= !raising;
                if expired {
                    // Not one frame of a release: at rest from the first frame
                    // that finds the raise over.
                    for frame in frames {
                        assert_eq!(frame.weight, 0.0, "{label}: at rest once raised");
                        assert_eq!(frame.offset, Default::default(), "{label}");
                    }
                }
            }
            assert!(peak > 0.85, "{label}: lowered to {peak}");
            assert!(expired, "{label}");
            if raise_ms > 17 {
                assert_eq!(raised_from, Some(1.0), "{label}: raises from full");
            }
        }
    }
}

#[test]
fn switch_weight_zero_durations_never_flicker() {
    for (lower_ms, raise_ms) in [(0, 200), (150, 0), (0, 0)] {
        for mid_raise in [false, true] {
            for alphas in [&TICK_FRAMES[..], &[0.0], &[0.3], &[0.999], &[]] {
                // An empty pattern is a frame every second tick.
                let label = format!("{lower_ms}/{raise_ms} ms, mid_raise={mid_raise}, {alphas:?}");
                let mut rig = Rig::new(&[weapon(lower_ms, raise_ms); 2]);
                let mut frames = vec![];
                let play = |rig: &mut Rig, select| {
                    if alphas.is_empty() {
                        rig.tick(select);
                        rig.play(None, &[0.4])
                    } else {
                        rig.play(select, alphas)
                    }
                };
                frames.extend(play(&mut rig, None));
                frames.extend(play(&mut rig, Some(1)));
                let second_press = if mid_raise { 4 } else { 40 };
                for _ in 0..second_press {
                    frames.extend(play(&mut rig, None));
                }
                frames.extend(play(&mut rig, Some(0)));
                for _ in 0..40 {
                    frames.extend(play(&mut rig, None));
                }
                assert!(frames.iter().all(|frame| frame.weight.is_finite()));
                assert_eq!(last(&frames).weight, 0.0, "{label}");
                if raise_ms == 0 && lower_ms == 0 {
                    assert!(frames.iter().all(|frame| frame.weight == 0.0), "{label}");
                }

                // On one weapon the weight falls, then rises. Any frame above
                // both its neighbours is a flicker.
                for of_one in frames.chunk_by(|a, b| a.weapon == b.weapon) {
                    for trio in of_one.windows(3) {
                        assert!(
                            trio[1].weight <= trio[0].weight.max(trio[2].weight),
                            "{label}: {trio:?}"
                        );
                    }
                }
                for pair in frames.windows(2).filter(|p| p[0].weapon != p[1].weapon) {
                    let expected = if raise_ms == 0 { 0.0 } else { 1.0 };
                    if !alphas.is_empty() {
                        assert_eq!(pair[1].weight, expected, "{label}: as it appears");
                    }
                    if lower_ms == 0 && !mid_raise {
                        assert_eq!(pair[0].weight, 0.0, "{label}: no lower to see");
                    }
                }
            }
        }
    }
}

#[test]
fn switch_weight_is_monotonic_across_tick_rates() {
    for tick_hz in [30.0_f32, 60.0, 240.0] {
        for ms in [101, 137, 150, 233] {
            let label = format!("{tick_hz} Hz, {ms} ms");
            let mut rig = Rig::with_player(1.0 / tick_hz, &[weapon(ms, ms); 2], &vaulter(420.0));
            let mut previous = last(&rig.play(None, &TICK_FRAMES));
            let ramp = [ms as f32 / 1000.0];
            let ticks = (0.6 * tick_hz) as u32;
            for tick in 0..ticks {
                let raising_before = rig.active_slot() == 1;
                let frames = rig.play((tick == 0).then_some(1), &TICK_FRAMES);
                let raising = rig.active_slot() == 1;
                if raising && !raising_before {
                    assert_eq!(frames[0].weight, 1.0, "{label}");
                    // The expiring tick is never drawn on the outgoing weapon.
                    let tail = 1.5 * 1000.0 / (tick_hz * ms as f32) + EPS;
                    assert!(1.0 - previous.weight <= tail, "{label}: {previous:?}");
                    previous = frames[0];
                }
                for frame in &frames {
                    let moved = frame.weight - previous.weight;
                    if raising {
                        assert!(moved <= 0.0, "{label}: raise went back by {moved}");
                    } else {
                        assert!(moved >= 0.0, "{label}: lower went back by {moved}");
                    }
                    // The last sliver of a raise ends at rest, not by easing.
                    if rig.hand().unwrap().equip.is_some() {
                        assert_no_step(previous, &[*frame], &ramp, &label);
                    }
                    previous = *frame;
                }
                assert_eq!(
                    rig.frame_after(0.999, 0.0),
                    previous.weight,
                    "{label}: held"
                );
            }
            assert_eq!(previous.weight, 0.0, "{label}");
        }
    }
}

#[test]
fn lower_starts_from_the_presented_weight() {
    type Lead = fn(&mut Rig) -> Shown;
    fn rested(rig: &mut Rig) -> Shown {
        last(&rig.play(None, &TICK_FRAMES))
    }
    fn mid_raise(rig: &mut Rig) -> Shown {
        rested(rig);
        while !(rig.active_slot() == 1) {
            let press = (rig.hand().unwrap().equip.is_none()).then_some(1);
            rig.play(press, &TICK_FRAMES);
        }
        last(&rig.play_for(5, &TICK_FRAMES))
    }
    fn mid_lower(rig: &mut Rig) -> Shown {
        rested(rig);
        last(&press(rig, 1, 6, &TICK_FRAMES))
    }
    fn refused_and_releasing(rig: &mut Rig) -> Shown {
        mid_lower(rig);
        rig.refuse(1, 0);
        last(&rig.play_for(2, &TICK_FRAMES))
    }
    fn refused_since_the_last_frame(rig: &mut Rig) -> Shown {
        let shown = mid_lower(rig);
        rig.refuse(1, 0);
        shown
    }
    // The new lower's first tick reads the same as the old one's.
    fn refused_after_one_tick(rig: &mut Rig) -> Shown {
        rested(rig);
        let shown = last(&press(rig, 1, 1, &TICK_FRAMES));
        rig.refuse(1, 0);
        shown
    }
    fn dropped_and_releasing(rig: &mut Rig) -> Shown {
        mid_lower(rig);
        rig.drop_slot(0);
        last(&rig.play_for(2, &TICK_FRAMES))
    }
    fn vault_bringing_it_back_up(rig: &mut Rig) -> Shown {
        rig.walk_into_vault();
        let mut before = Shown { ..rested(rig) };
        loop {
            let now = last(&rig.play(None, &TICK_FRAMES));
            if now.weight < before.weight && now.weight < 0.8 {
                return now;
            }
            before = now;
        }
    }

    let cases: [(&str, Lead); 6] = [
        ("mid-raise", mid_raise),
        ("releasing after a refusal", refused_and_releasing),
        (
            "refusal and press in one frame",
            refused_since_the_last_frame,
        ),
        ("refusal after one tick", refused_after_one_tick),
        ("releasing after a drop", dropped_and_releasing),
        ("a vault bringing it back up", vault_bringing_it_back_up),
    ];
    for (label, lead) in cases {
        let mut rig = Rig::new(&[weapon(150, 200); 3]);
        let from = lead(&mut rig);
        assert!(from.weight > 0.0 && from.weight < 0.95, "{label}: {from:?}");
        let held = rig.active_slot();
        let mut previous = from;
        let mut frames = rig.play(Some(2), &TICK_FRAMES);
        // The new lower moves the weapon at once, not when it passes the old.
        let mut moved_within = 0;
        while rig.active_slot() == held {
            moved_within += u32::from(previous.weight <= from.weight);
            for &frame in &frames {
                assert!(
                    frame.weight >= previous.weight,
                    "{label}: rose first, {} after {}",
                    frame.weight,
                    previous.weight
                );
                assert_no_step(previous, &[frame], &[0.15], label);
                previous = frame;
            }
            frames = rig.play(None, &TICK_FRAMES);
        }
        assert!(previous.weight > 0.9, "{label}: reached {previous:?}");
        assert!(moved_within <= 3, "{label}: held for {moved_within} ticks");
        assert_eq!(frames[0].weight, 1.0, "{label}");
    }
}

#[test]
fn ended_switch_releases_the_presented_weight_over_a_tenth_of_a_second() {
    // The incoming weapon's own durations have no say in it.
    for raise_ms in [0, 40, 900] {
        let label = format!("refused, raiseMs={raise_ms}");
        let mut rig = Rig::new(&[weapon(150, raise_ms); 2]);
        let from = last(&press(&mut rig, 1, 6, &TICK_FRAMES));
        rig.refuse(1, 0);
        assert_releases(from, &rig.play_for(12, &TICK_FRAMES), &label);
    }
}

#[test]
fn repoint_keeps_weight_and_swaps_pose() {
    use crate::viewmodel::motion::offset::ViewmodelOffset;
    use postretro_foundation::{
        ENGINE_LOWERED_POSE, ViewmodelMotionDescriptor, ViewmodelMotionGroup, ViewmodelMotionPose,
    };

    let far = ViewmodelMotionPose {
        position_from_center: postretro_foundation::ViewmodelMotionOffset {
            right: 0.3,
            up: -0.9,
            forward: -0.2,
        },
        ..Default::default()
    };
    for tick_hz in [30.0_f32, 60.0, 240.0] {
        for (lower_ms, raise_ms) in [(150, 200), (137, 233)] {
            let label = format!("{tick_hz} Hz, {lower_ms}/{raise_ms} ms");
            let weapons = [
                weapon(lower_ms, raise_ms),
                weapon(lower_ms, raise_ms).with(ViewmodelMotionDescriptor {
                    lowered: Some(ViewmodelMotionGroup::On(far)),
                    ..Default::default()
                }),
            ];
            let mut rig = Rig::with_player(1.0 / tick_hz, &weapons, &vaulter(420.0));
            let from = last(&rig.play(None, &TICK_FRAMES));
            let frames = press(&mut rig, 1, (0.5 * tick_hz) as u32, &TICK_FRAMES);
            for frame in &frames {
                let pose = if frame.weapon == Some(rig.weapons[0]) {
                    ENGINE_LOWERED_POSE
                } else {
                    far
                };
                assert_eq!(
                    frame.offset,
                    ViewmodelOffset::from_pose(pose.scaled(frame.weight)),
                    "{label}"
                );
            }
            // The outgoing weapon's last tick is never drawn, so the swap may
            // cover that tick on top of its own frame.
            let swap = frames
                .windows(2)
                .position(|pair| pair[0].weapon != pair[1].weapon)
                .unwrap();
            let ramp = lower_ms.min(raise_ms) as f32 / 1000.0;
            assert_no_step(from, &frames[..=swap], &[ramp], &label);
            let hidden = 1.5 / (tick_hz * ramp) + EPS;
            let stepped = frames[swap + 1].weight - frames[swap].weight;
            assert!((0.0..=hidden).contains(&stepped), "{label}: {stepped}");
            // The raise's own last tick is never drawn either: the weapon is
            // idle by then.
            let raised = &frames[swap + 1..];
            let ended = raised.iter().position(|frame| !frame.switching).unwrap();
            assert_eq!(raised[ended].weight, 0.0, "{label}");
            assert_no_step(raised[0], &raised[1..ended], &[ramp], &label);
            assert!(raised[ended - 1].weight <= hidden, "{label}");
        }
    }
}

#[test]
fn drop_mid_switch_releases_the_weight() {
    // Mid-lower and mid-raise, onto the target, onto another weapon, and onto
    // nothing at all.
    for held in [1, 2, 3] {
        for ticks in [6, 14] {
            let label = format!("{held} held, {ticks} ticks in");
            let mut rig = Rig::new(&[weapon(150, 200); 3][..held]);
            let mut from = last(&rig.play(None, &TICK_FRAMES));
            if held == 1 {
                // Nothing to switch to; a vault has it lowered instead.
                rig.walk_into_vault();
                from = last(&rig.play_for(ticks, &TICK_FRAMES));
            } else {
                for tick in 0..ticks {
                    from = last(&rig.play((tick == 0).then_some(1), &TICK_FRAMES));
                }
            }
            rig.drop_slot(rig.active_slot());
            assert_eq!(rig.hand().is_some(), held > 1, "{label}");
            assert_releases(from, &rig.play_for(12, &TICK_FRAMES), &label);
        }
    }
}

#[test]
fn duration_refresh_mid_transition_moves_nothing() {
    // Presses at 0; the edit lands mid-lower or mid-raise.
    for edit_at in [4, 13] {
        for edited in [weapon(900, 900), weapon(0, 0)] {
            let mut rig = Rig::new(&[weapon(150, 200); 2]);
            let mut untouched = Rig::new(&[weapon(150, 200); 2]);
            for tick in 0..40 {
                let select = (tick == 0).then_some(1);
                if tick == edit_at {
                    let slot = rig.active_slot();
                    assert!(rig.hand().unwrap().equip.is_some());
                    let state = rig.motion;
                    rig.hot_reload(slot, edited);
                    assert_eq!(rig.live_weapon(slot).lower_ms, edited.lower_ms);
                    assert_eq!(rig.motion, state);
                }
                let shown: Vec<f32> = rig
                    .play(select, &TICK_FRAMES)
                    .iter()
                    .map(|frame| frame.weight)
                    .collect();
                let expected: Vec<f32> = untouched
                    .play(select, &TICK_FRAMES)
                    .iter()
                    .map(|frame| frame.weight)
                    .collect();
                assert_eq!(shown, expected, "edit at {edit_at}, tick {tick}");
            }
        }
    }
}
