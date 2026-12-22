// Tests: the reload dip, through the whole layer, over reloads the
// authoritative sim runs itself.

use postretro_foundation::{ReloadStyle, ViewmodelMotionDescriptor};

use super::super::motion_test_fixtures::*;
use super::*;
use crate::view_feel::presented_weight::MIN_RELEASE_S;

const TICK_RATES_HZ: [f32; 3] = [30.0, 60.0, 240.0];

fn last(frames: &[Shown]) -> Shown {
    *frames.last().unwrap()
}

fn rig_at(tick_hz: f32, weapons: &[Weapon]) -> Rig {
    Rig::with_player(1.0 / tick_hz, weapons, &vaulter(420.0))
}

/// Press reload and present `seconds` from there. Returns the instant the press
/// took effect with the frames.
fn reload_for(rig: &mut Rig, tick_hz: f32, seconds: f32) -> (f32, Vec<Shown>) {
    let pressed_s = last(&rig.play_host(Press::Nothing, &[0.0])).at_s + 1.0 / tick_hz;
    let mut frames = rig.play_host(Press::Reload, &TICK_FRAMES);
    for _ in 1..(seconds * tick_hz) as u32 {
        frames.extend(rig.play_host(Press::Nothing, &TICK_FRAMES));
    }
    (pressed_s, frames)
}

/// Assert the total offset never moves faster than a dip and a lower could, each
/// over its shortest ramp: a smoothstep's steepest slope is 1.5.
fn assert_offset_never_steps(frames: &[Shown], dip_s: f32, lower_s: f32, label: &str) {
    for pair in frames.windows(2) {
        let frame_s = pair[1].at_s - pair[0].at_s;
        let moved = pair[1].shift() - pair[0].shift();
        // The rig's dip is 0.2 m across and 0.1 m down, the engine's lower 0.5
        // m down.
        let dip = 1.5 * frame_s / dip_s;
        let lower = 1.5 * frame_s / lower_s;
        assert!(
            moved.x.abs() <= DIP_RIGHT * dip + EPS,
            "{label}: {pair:?}, across by {}",
            moved.x
        );
        assert!(
            moved.y.abs() <= 0.1 * dip + 0.5 * lower + EPS,
            "{label}: {pair:?}, down by {}",
            moved.y
        );
        let turn = |frame: &Shown| {
            glam::Quat::from_mat4(&frame.offset.apply(glam::Mat4::IDENTITY)).normalize()
        };
        let turned = turn(&pair[0]).angle_between(turn(&pair[1])).to_degrees();
        // f32 angles this small resolve to about a tenth of a degree.
        assert!(
            turned <= 12.0 * dip + 15.0 * lower + 0.1,
            "{label}: {pair:?}, turned by {turned}"
        );
    }
}

/// How often the dip came up to a peak past half weight and went back below it.
fn dips(frames: &[Shown]) -> usize {
    frames
        .windows(2)
        .filter(|pair| pair[0].dip() < 0.5 && pair[1].dip() >= 0.5)
        .count()
}

#[test]
fn reload_dip_follows_magazine_and_per_shell_progress() {
    let (ease_in, ease_out) = (0.25, 0.3);
    let shares = EaseShares { ease_in, ease_out };
    for tick_hz in TICK_RATES_HZ {
        // Whole ticks and not.
        for (style, ms, missing) in [
            (ReloadStyle::Magazine, 1000, 5),
            (ReloadStyle::Magazine, 733, 5),
            (ReloadStyle::PerShell, 450, 3),
            (ReloadStyle::PerShell, 437, 4),
        ] {
            let label = format!("{tick_hz} Hz, {style:?} of {ms} ms");
            let cycles = match style {
                ReloadStyle::Magazine => 1,
                ReloadStyle::PerShell => missing as usize,
            };
            let held = weapon(150, 200)
                .with(reload_dip(ease_in, ease_out))
                .reloading(style, ms, missing);
            let mut rig = rig_at(tick_hz, &[held]);
            for frame in rig.play_host(Press::Nothing, &TICK_FRAMES) {
                assert_eq!(frame.offset, Default::default(), "{label}: at rest");
            }
            let cycle_s = ms as f32 / 1000.0;
            let total_s = cycle_s * cycles as f32;
            let (pressed_s, frames) = reload_for(&mut rig, tick_hz, total_s + 0.5);
            let since_press = |frame: &Shown| frame.at_s - pressed_s;

            // A frame late in a cycle can trail a tick into the next one.
            let tick = 1.0 / tick_hz;
            let slack = 1.5 * tick / (cycle_s * ease_in) + EPS;
            for frame in &frames {
                assert_eq!(frame.weight, 0.0, "{label}: a reload lowers nothing");
                let at_s = since_press(frame);
                if at_s >= total_s {
                    continue;
                }
                let into = at_s % cycle_s;
                let expected = shares.envelope(into / cycle_s);
                let near_an_end = into < 2.0 * tick || into > cycle_s - 2.0 * tick;
                let releasing = at_s > cycle_s && into < cycle_s * ease_out;
                if at_s < cycle_s && !near_an_end {
                    assert!((frame.dip() - expected).abs() < EPS, "{label}: {frame:?}");
                } else if !releasing {
                    assert!((frame.dip() - expected).abs() < slack, "{label}: {frame:?}");
                }
            }
            for pair in frames.windows(2) {
                let ramping =
                    |frame: &Shown| frame.at_s > 0.05 * cycle_s && frame.at_s < 0.2 * cycle_s;
                if pair.iter().all(ramping) {
                    assert!(pair[1].dip() > pair[0].dip(), "{label}: moves every frame");
                }
            }
            assert_eq!(dips(&frames), cycles, "{label}");
            assert_offset_never_steps(&frames, cycle_s * ease_in / 2.0, 0.15, &label);
            assert_eq!(
                last(&frames).offset,
                Default::default(),
                "{label}: back at rest"
            );
        }
    }
}

#[test]
fn reload_dip_without_an_ease_out_is_released_from_full_weight() {
    for tick_hz in TICK_RATES_HZ {
        for (style, missing) in [(ReloadStyle::Magazine, 5), (ReloadStyle::PerShell, 2)] {
            let label = format!("{tick_hz} Hz, {style:?}");
            let held = weapon(150, 200)
                .with(reload_dip(0.2, 0.0))
                .reloading(style, 500, missing);
            let mut rig = rig_at(tick_hz, &[held]);
            let cycles = if style == ReloadStyle::Magazine { 1 } else { 2 };
            let (pressed_s, frames) = reload_for(&mut rig, tick_hz, 0.5 * cycles as f32 + 0.3);
            let end_s = pressed_s + 0.5 * cycles as f32;
            for frame in &frames {
                if frame.at_s > end_s - 0.3 && frame.at_s < end_s - 1.0 / tick_hz {
                    assert!((frame.dip() - 1.0).abs() < EPS, "{label}: {frame:?}");
                }
                if frame.at_s > end_s + MIN_RELEASE_S + 1.0 / tick_hz {
                    assert_eq!(frame.offset, Default::default(), "{label}: {frame:?}");
                }
            }
            // A release and the next shell's own ramp are both 0.1 s.
            assert_offset_never_steps(&frames, 0.1, 0.15, &label);
        }
    }
}

#[test]
fn cancelled_reload_releases_and_switch_takes_over() {
    let shells = |motion| {
        weapon(150, 200)
            .with(motion)
            .reloading(ReloadStyle::PerShell, 500, 4)
    };
    // Release over the shell's time by its `easeOut`.
    let dip = reload_dip(0.2, 0.3);
    let release_s = 0.15;
    for tick_hz in TICK_RATES_HZ {
        // Coming down, held down, coming back up, and at a later shell's start.
        for cancel_s in [0.06, 0.3, 0.42, 0.53] {
            let label = format!("{tick_hz} Hz, fired at {cancel_s} s");
            let mut rig = rig_at(tick_hz, &[shells(dip)]);
            let from = last(&reload_for(&mut rig, tick_hz, cancel_s).1);
            assert!(from.dip() > 0.0, "{label}");
            let mut frames = vec![last(&rig.play_host(Press::Fire, &TICK_FRAMES))];
            assert!(rig.hand().unwrap().reload.is_none(), "{label}: cancelled");
            let shot = rig.live_weapon(0);
            assert_eq!(shot.shells_fired, 1, "{label}: by a shot");
            for _ in 0..(0.3 * tick_hz) as u32 {
                frames.extend(rig.play_host(Press::Nothing, &TICK_FRAMES));
            }
            for pair in frames.windows(2) {
                assert!(pair[1].dip() <= pair[0].dip(), "{label}: only releases");
            }
            assert!(frames[0].dip() <= from.dip(), "{label}");
            assert_offset_never_steps(&frames, release_s, 0.15, &label);
            assert_eq!(last(&frames).offset, Default::default(), "{label}");
        }
    }

    // A switch, onto a weapon that dips the same way, the other way, or never.
    let mut other_way = reload_dip(0.2, 0.3);
    let Some(ViewmodelMotionGroup::On(group)) = other_way.reload_dip.as_mut() else {
        unreachable!()
    };
    group.pose = group.pose.scaled(-1.0);
    let never = ViewmodelMotionDescriptor {
        reload_dip: Some(ViewmodelMotionGroup::Off),
        ..Default::default()
    };
    for tick_hz in TICK_RATES_HZ {
        for (incoming, motion) in [("same", dip), ("other", other_way), ("never", never)] {
            // The lower ends inside the release, or in the press's own tick.
            for (lower_ms, raise_ms) in [(50, 200), (150, 200), (0, 200), (0, 0)] {
                let label = format!("{tick_hz} Hz, {incoming}, {lower_ms}/{raise_ms} ms");
                let outgoing = Weapon {
                    lower_ms,
                    ..shells(dip)
                };
                let mut rig = rig_at(tick_hz, &[outgoing, weapon(150, raise_ms).with(motion)]);
                let before = last(&reload_for(&mut rig, tick_hz, 0.3).1);
                assert!((before.dip() - 1.0).abs() < EPS, "{label}");
                let mut frames = vec![before];
                frames.extend(rig.play_host(Press::Select(1), &TICK_FRAMES));
                for _ in 0..(0.5 * tick_hz) as u32 {
                    frames.extend(rig.play_host(Press::Nothing, &TICK_FRAMES));
                }

                for pair in frames.windows(2) {
                    let bound = 1.5 * (pair[1].at_s - pair[0].at_s) / release_s + EPS;
                    let fell = pair[0].dip() - pair[1].dip();
                    assert!((-EPS..=bound).contains(&fell), "{label}: {pair:?}");
                }
                let repoint = frames
                    .iter()
                    .position(|frame| frame.weapon == Some(rig.weapons[1]))
                    .unwrap();
                if lower_ms < 150 {
                    assert!(frames[repoint].dip() > 0.1, "{label}: still releasing");
                }
                if lower_ms > 0 {
                    // The dip and the lower on one weapon, as one offset.
                    let lower_s = lower_ms as f32 / 1000.0;
                    let held = &frames[..repoint];
                    assert_offset_never_steps(held, release_s, lower_s, &label);
                    for pair in held.windows(2) {
                        assert!(pair[1].weight >= pair[0].weight, "{label}");
                    }
                }
                assert_eq!(last(&frames).offset, Default::default(), "{label}");
            }
        }
    }
}

#[test]
fn reload_after_a_cancelled_one_leaves_its_release_alone() {
    let dip = reload_dip(0.2, 0.2);
    // An instant switch, so nothing but the dip moves the weapon.
    let reloads = |ms| {
        weapon(0, 0)
            .with(dip)
            .reloading(ReloadStyle::Magazine, ms, 3)
    };
    for tick_hz in TICK_RATES_HZ {
        for (first_ms, second_ms) in [(500, 2500), (2500, 500)] {
            // The next reload starts inside the slow weapon's release, and
            // after the quick one's is over.
            for wait_s in [0.12, 0.25, 0.4] {
                let label = format!("{tick_hz} Hz, {first_ms} then {second_ms} ms, {wait_s} s");
                let mut rig = rig_at(tick_hz, &[reloads(first_ms), reloads(second_ms)]);
                let from = last(&reload_for(&mut rig, tick_hz, first_ms as f32 * 0.0005).1);
                assert!((from.dip() - 1.0).abs() < EPS, "{label}");
                let mut frames = vec![from];
                frames.extend(rig.play_host(Press::Select(1), &TICK_FRAMES));
                for _ in 1..(wait_s * tick_hz) as u32 {
                    frames.extend(rig.play_host(Press::Nothing, &TICK_FRAMES));
                }
                frames.extend(rig.play_host(Press::Reload, &TICK_FRAMES));
                assert!(rig.hand().unwrap().reload.is_some(), "{label}: reloads");
                for _ in 0..(0.3 * tick_hz) as u32 {
                    frames.extend(rig.play_host(Press::Nothing, &TICK_FRAMES));
                }
                // Both weapons' shortest ramp is a fifth of the quick reload.
                for pair in frames.windows(2) {
                    let bound = 1.5 * (pair[1].at_s - pair[0].at_s) / 0.1 + EPS;
                    let moved = (pair[1].dip() - pair[0].dip()).abs();
                    assert!(moved <= bound, "{label}: {pair:?}");
                }
            }
        }
    }
}

#[test]
fn hot_reload_of_the_dip_mid_reload_keeps_the_reload_and_releases_when_off() {
    let held =
        weapon(150, 200)
            .with(reload_dip(0.2, 0.2))
            .reloading(ReloadStyle::Magazine, 1000, 5);
    let mut rig = rig_at(60.0, &[held]);
    reload_for(&mut rig, 60.0, 0.4);

    // Other content on the same weapon moves nothing.
    let state = rig.motion;
    rig.hot_reload(
        0,
        Weapon {
            lower_ms: 900,
            ..held
        },
    );
    assert_eq!(rig.motion, state);
    assert!((last(&rig.play_host(Press::Nothing, &TICK_FRAMES)).dip() - 1.0).abs() < EPS);

    let before = last(&rig.play_host(Press::Nothing, &TICK_FRAMES));
    let off = ViewmodelMotionDescriptor {
        reload_dip: Some(ViewmodelMotionGroup::Off),
        ..Default::default()
    };
    rig.hot_reload(0, held.with(off));
    let mut frames = vec![before];
    for _ in 0..20 {
        frames.extend(rig.play_host(Press::Nothing, &TICK_FRAMES));
    }
    assert!(rig.hand().unwrap().reload.is_some(), "still reloading");
    assert_offset_never_steps(&frames, 0.2, 0.15, "turned off");
    assert_eq!(last(&frames).offset, Default::default());
}

#[test]
fn cycle_first_seen_ahead_of_the_last_one_eases_in() {
    // A client waiting on a lost stream can hold a shell part way down, and
    // see the next one first at a later progress: it never falls back.
    let group = reload_dip(0.2, 0.2).reload_dip.unwrap();
    let frame_s = 1.0 / 240.0;
    let mut dip = ReloadDip::default();
    let mut advance = |progress, begins| {
        let cycle = ReloadCycle {
            progress,
            length_s: 1.0,
            begins,
        };
        let pose = dip.advance(Some(cycle), group, frame_s);
        pose.position_from_center.right / DIP_RIGHT
    };
    let mut last = 0.0;
    for frame in 0..100 {
        last = advance((frame as f32 * frame_s).min(0.1), frame == 0);
    }
    assert!((last - 0.5).abs() < EPS, "held part way down, {last}");
    for frame in 0..60 {
        let shown = advance(0.5 + frame as f32 * frame_s, frame == 0);
        // The release and the ramp are at least 0.1 s each.
        let bound = 1.5 * frame_s / 0.1;
        assert!((shown - last).abs() <= bound, "{last} to {shown}");
        last = shown;
    }
    assert!((last - 1.0).abs() < EPS);
}

#[test]
fn reload_dip_sums_with_the_lowered_delta_as_one_turn() {
    use postretro_foundation::{ENGINE_LOWERED_POSE, ViewmodelMotionOffset};

    let held =
        weapon(200, 200)
            .with(reload_dip(0.2, 0.5))
            .reloading(ReloadStyle::Magazine, 1000, 5);
    let mut rig = rig_at(60.0, &[held; 2]);
    reload_for(&mut rig, 60.0, 0.4);
    let mut overlapping = 0;
    for tick in 0..11 {
        let press = if tick == 0 {
            Press::Select(1)
        } else {
            Press::Nothing
        };
        for frame in rig.play_host(press, &TICK_FRAMES) {
            let (weight, dip) = (frame.weight, frame.dip());
            let mut expected = ENGINE_LOWERED_POSE.scaled(weight);
            // The dip's own 0.2 m right, 0.1 m down and 12 degrees of roll.
            let lowered = expected.position_from_center;
            expected.position_from_center = ViewmodelMotionOffset {
                right: lowered.right + 0.2 * dip,
                up: lowered.up - 0.1 * dip,
                forward: lowered.forward,
            };
            expected.rotation.roll += 12.0 * dip;
            let expected = crate::viewmodel::motion::offset::ViewmodelOffset::from_pose(expected);
            assert!(
                frame
                    .offset
                    .apply(glam::Mat4::IDENTITY)
                    .abs_diff_eq(expected.apply(glam::Mat4::IDENTITY), EPS),
                "{frame:?}"
            );
            overlapping += usize::from(weight > 0.1 && dip > 0.1);
        }
    }
    assert!(overlapping > 5, "both at once, {overlapping} frames");
}
