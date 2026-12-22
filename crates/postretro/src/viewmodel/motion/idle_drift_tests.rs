// Tests: the idle drift, over a weapon the sim keeps busy and lets go again.

use postretro_foundation::ReloadStyle;

use super::super::motion_test_fixtures::*;
use super::*;

fn drift(pose: ViewmodelMotionPose, frequency: f32) -> ViewmodelMotionGroup<ViewmodelIdleDrift> {
    ViewmodelMotionGroup::On(ViewmodelIdleDrift { pose, frequency })
}

fn both_axes(right: f32, up: f32) -> ViewmodelMotionPose {
    ViewmodelMotionPose {
        position_from_center: ViewmodelMotionOffset {
            right,
            up,
            forward: 0.0,
        },
        ..Default::default()
    }
}

/// The most a drift through `size` at `frequency` moves in `seconds`, while it
/// fades out or hands over at once. A smoothstep's steepest slope is 1.5.
fn most_moved(size: f32, frequency: f32, seconds: f32) -> f32 {
    size * seconds * (TAU * frequency + 1.5 / FADE_OUT_S + 1.5 / HANDOVER_S) + EPS
}

fn assert_never_steps(frames: &[Shown], size: f32, frequency: f32, label: &str) {
    for pair in frames.windows(2) {
        let moved = (pair[1].shift() - pair[0].shift()).abs();
        let bound = most_moved(size, frequency, pair[1].at_s - pair[0].at_s);
        assert!(
            moved.max_element() <= bound,
            "{label}: {:?} to {:?}",
            pair[0].shift(),
            pair[1].shift()
        );
    }
}

#[test]
fn idle_drift_rounds_a_loop_within_its_delta() {
    let pose = ViewmodelMotionPose {
        position_from_center: ViewmodelMotionOffset {
            right: 0.02,
            up: -0.03,
            forward: 0.01,
        },
        rotation: ViewmodelMotionRotation {
            yaw: 1.0,
            pitch: -2.0,
            roll: 3.0,
        },
    };
    let read = |pose: ViewmodelMotionPose| {
        let (offset, rotation) = (pose.position_from_center, pose.rotation);
        [
            offset.right,
            offset.up,
            offset.forward,
            rotation.yaw,
            rotation.pitch,
            rotation.roll,
        ]
    };
    let mut state = IdleDrift::default();
    let dt = 1.0 / 60.0;
    let first = state.advance(true, drift(pose, 0.5), dt);
    for (shown, delta) in read(first).into_iter().zip(read(pose)) {
        assert!(shown.abs() < 0.01 * delta.abs(), "starts from rest");
    }
    for _ in 0..60 {
        state.advance(true, drift(pose, 0.5), dt);
    }
    let shown: Vec<_> = (0..240)
        .map(|_| read(state.advance(true, drift(pose, 0.5), dt)))
        .collect();
    for (axis, delta) in read(pose).into_iter().enumerate() {
        let furthest = shown.iter().map(|shown| shown[axis].abs());
        let furthest = furthest.fold(0.0, f32::max);
        assert!(furthest <= delta.abs() && furthest > 0.99 * delta.abs());
        // Two seconds a cycle: the same place 120 frames later.
        for frame in 0..120 {
            assert!((shown[frame][axis] - shown[frame + 120][axis]).abs() < 1.0e-3 * delta.abs());
        }
    }
    // Side to side and up and down are never still together.
    for shown in shown {
        assert!((shown[0] / 0.02).hypot(shown[1] / 0.03) > 0.99);
    }
}

#[test]
fn idle_drift_fades_with_weapon_state() {
    let size = 0.05;
    let held = weapon(150, 200)
        .with(idle_drift(both_axes(size, size), 0.8))
        .reloading(ReloadStyle::Magazine, 600, 3);
    // A reload this peer runs, a switch, and a burst.
    for (label, press) in [
        ("reload", Press::Reload),
        ("switch", Press::Select(1)),
        ("burst", Press::Fire),
    ] {
        let held = Weapon {
            burst_ms: 300,
            ..held
        };
        let mut rig = Rig::new(&[held; 2]);
        let mut frames = Vec::new();
        for _ in 0..60 {
            frames.extend(rig.play_host(Press::Nothing, &TICK_FRAMES));
        }
        assert!(frames.last().unwrap().shift().length() > 0.9 * size);
        frames.extend(rig.play_host(press, &TICK_FRAMES));
        let mut idle_again = None;
        for tick in 0..90 {
            let shown = rig.play_host(Press::Nothing, &TICK_FRAMES);
            let hand = rig.hand().unwrap();
            if !hand.idle {
                assert!(idle_again.is_none(), "{label}: busy once");
                // A lower moves the weapon down as well; X is the drift's own.
                if tick >= 10 {
                    assert!(shown.iter().all(|frame| frame.shift().x == 0.0), "{label}");
                }
            } else if idle_again.is_none() {
                assert!(tick > 15, "{label}: busy long enough to fade out");
                idle_again = Some(frames.len());
            }
            frames.extend(shown);
        }
        // The loop starts at its side: X there is the authored delta × cos.
        let back = frames.last().unwrap();
        let phase = f64::from(back.at_s) * 0.8;
        let expected = f64::from(size) * (phase * std::f64::consts::TAU).cos();
        assert!(
            (f64::from(back.shift().x) - expected).abs() < 1.0e-3,
            "{label}: back in where it would have been: {} for {expected}",
            back.shift().x
        );
        let returned = &frames[idle_again.unwrap()..];
        assert!(returned[0].shift().x.abs() < 0.01 * size, "{label}");
        if press == Press::Select(1) {
            for pair in frames.windows(2) {
                let moved = (pair[1].shift().x - pair[0].shift().x).abs();
                assert!(moved <= most_moved(size, 0.8, pair[1].at_s - pair[0].at_s));
            }
        } else {
            assert_never_steps(&frames, size, 0.8, label);
        }
    }
}

#[test]
fn idle_drift_turns_round_mid_fade_without_a_step() {
    let pose = both_axes(0.05, 0.05);
    let dt = 1.0 / 240.0;
    let mut state = IdleDrift::default();
    let mut last = ViewmodelMotionPose::default();
    let mut lowest_fade = 1.0_f32;
    for frame in 0..960 {
        // Idle for a second, then busy for a few frames at a time.
        let idle = frame < 240 || frame / 24 % 2 == 0;
        let shown = state.advance(idle, drift(pose, 1.0), dt);
        let (now, before) = (shown.position_from_center, last.position_from_center);
        let bound = most_moved(0.05, 1.0, dt);
        assert!((now.right - before.right).abs() < bound, "frame {frame}");
        assert!((now.up - before.up).abs() < bound, "frame {frame}");
        if frame > 240 {
            lowest_fade = lowest_fade.min(state.fade);
            assert!(state.fade < 1.0 || idle);
        }
        last = shown;
    }
    assert!((0.0..0.5).contains(&lowest_fade), "{lowest_fade}");
}

#[test]
fn idle_drift_fades_out_in_finite_time_and_its_phase_runs_on() {
    let pose = both_axes(0.05, 0.05);
    let mut state = IdleDrift::default();
    state.advance(true, drift(pose, 0.25), 1.0);
    assert_eq!((state.phase, state.fade), (0.25, 1.0));
    state.advance(false, drift(pose, 0.25), FADE_OUT_S * 0.9);
    assert!(state.fade > 0.0);
    let shown = state.advance(false, drift(pose, 0.25), FADE_OUT_S * 0.2);
    assert_eq!(shown, ViewmodelMotionPose::default());
    let phase = state.phase;
    state.advance(false, drift(pose, 0.25), 1.0);
    assert!((state.phase - phase - 0.25).abs() < 1.0e-5);
    // Nothing changes on a frame with no length.
    let held = state;
    state.advance(true, drift(pose, 0.25), 0.0);
    assert_eq!(state, held);
}

#[test]
fn idle_drift_hands_over_across_an_instant_switch() {
    let (size, frequency) = (0.05, 0.4);
    let drifting = weapon(0, 0).with(idle_drift(both_axes(size, size), frequency));
    for (label, next) in [
        ("none", weapon(0, 0)),
        (
            "another",
            weapon(0, 0).with(idle_drift(both_axes(-size, 0.2 * size), 1.1)),
        ),
    ] {
        for switch_tick in [15, 40, 63] {
            let mut rig = Rig::new(&[drifting, next]);
            let mut frames = Vec::new();
            for tick in 0..120 {
                let select = match tick {
                    _ if tick == switch_tick => Some(1),
                    // And back again before a handover has run.
                    _ if tick == switch_tick + 4 => Some(0),
                    _ if tick == switch_tick + 8 => Some(1),
                    _ => None,
                };
                frames.extend(rig.play(select, &TICK_FRAMES));
            }
            assert_eq!(rig.active_slot(), 1);
            assert_never_steps(&frames, 2.0 * size, 1.1, label);
            let end = frames.last().unwrap().shift();
            if label == "none" {
                assert_eq!(end, glam::Vec3::ZERO);
            } else {
                assert!((end.x / size).hypot(end.y / (0.2 * size)) > 0.99);
            }
        }
    }
}
