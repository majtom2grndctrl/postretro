// Tests: the fire and landing kicks, over shots and landings the sim makes.

use postretro_entities::EntityId;
use postretro_foundation::{ReloadStyle, ViewmodelMotionDescriptor};

use super::super::motion_test_fixtures::*;
use super::super::signals::{landings_of, shots_by};
use super::*;

const FRAME_RATES_HZ: [u32; 4] = [30, 60, 144, 240];

/// The shortest gap between two shots of any weapon in content/dev, ms: inside
/// the three-round bursts of `reference_rifle` and `selector_rifle`. Their
/// automatic fire is 110 ms apart.
const FASTEST_DEV_SHOT_GAP_MS: u32 = 80;

fn kick(pose: ViewmodelMotionPose, tension: f32) -> ViewmodelMotionGroup<ViewmodelKick> {
    ViewmodelMotionGroup::On(ViewmodelKick { pose, tension })
}

/// The offset toward the player, metres.
fn back(frame: &Shown) -> f32 {
    frame.shift().z
}

fn near(left: ViewmodelMotionPose, right: ViewmodelMotionPose, within: f32) -> bool {
    axes(left)
        .iter()
        .zip(axes(right))
        .all(|(left, right)| (left - right).abs() <= within)
}

/// Shots the layer counts for `pawn` in what the sim emitted since last frame.
/// A glow that warms with each shot counts the same ones.
fn shots(rig: &Rig, pawn: EntityId) -> u32 {
    let shots = shots_by(pawn, &rig.weapon_events);
    assert_eq!(crate::model_glow::shots_of(pawn, &rig.weapon_events), shots);
    shots
}

#[test]
fn each_local_shot_kicks_once() {
    let kicking = weapon(150, 200).with(fire_kick(delta(-0.03, 0.0), 18.0));
    // One shot, of one pellet or of many.
    for pellets in [1, 8] {
        let mut rig = Rig::new(&[Weapon { pellets, ..kicking }]);
        rig.host_tick(Press::Fire);
        assert_eq!(shots(&rig, rig.pawn), 1, "{pellets} pellets");
        rig.frame(0.0);
        assert!((back(&rig.last_shown()) - 0.03).abs() < EPS, "a whole kick");
        rig.host_tick(Press::Nothing);
        rig.frame(0.0);
        assert!(back(&rig.last_shown()) < 0.03, "and no other after it");
    }

    // Two in one frame add, up to what kicks may stack to.
    let mut rig = Rig::new(&[Weapon {
        burst_ms: 10,
        ..kicking
    }]);
    rig.host_tick(Press::Fire);
    rig.host_tick(Press::Nothing);
    assert_eq!(shots(&rig, rig.pawn), 2);
    rig.frame(0.0);
    assert!((back(&rig.last_shown()) - 0.045).abs() < EPS);

    // Three from one press, each on its own tick.
    let mut rig = Rig::new(&[Weapon {
        burst_ms: FASTEST_DEV_SHOT_GAP_MS,
        ..kicking
    }]);
    let mut kicks = Vec::new();
    for tick in 0..30 {
        let press = if tick == 0 {
            Press::Fire
        } else {
            Press::Nothing
        };
        rig.host_tick(press);
        if shots(&rig, rig.pawn) > 0 {
            kicks.push((tick, shots(&rig, rig.pawn)));
        }
        rig.frame(0.0);
    }
    assert_eq!(kicks, [(0, 1), (5, 1), (10, 1)]);

    // Nothing in the magazine: the pull clicks and the weapon stays put.
    let mut rig = Rig::new(&[kicking.reloading(ReloadStyle::Magazine, 1000, 8)]);
    rig.host_tick(Press::Fire);
    assert!(
        rig.weapon_events
            .iter()
            .any(|emission| emission.address == "dry_fire")
    );
    assert_eq!(shots(&rig, rig.pawn), 0);
    rig.frame(0.0);
    assert_eq!(rig.motion.offset(), Default::default());
}

#[test]
fn another_pawns_shot_on_a_host_kicks_nothing() {
    let kicking = weapon(150, 200).with(fire_kick(delta(-0.03, 0.0), 18.0));
    let mut rig = Rig::new(&[kicking]);
    let (other, held) = rig.spawn_pawn(&vaulter(420.0), 1);
    rig.host_tick_beside(Press::Nothing, Some((other, held[0])));
    assert_eq!(shots(&rig, other), 1, "a client's pawn fired on the host");
    assert_eq!(shots(&rig, rig.pawn), 0);
    rig.frame(0.0);
    assert_eq!(rig.motion.offset(), Default::default());

    // Both at once is still one kick.
    rig.host_tick_beside(Press::Fire, Some((other, held[0])));
    assert_eq!(shots(&rig, rig.pawn), 1);
    rig.frame(0.0);
    assert!((back(&rig.last_shown()) - 0.03).abs() < EPS);
}

#[test]
fn local_landing_kicks_once() {
    let held = weapon(150, 200).with(landing_kick(delta(-0.04, 0.0), 1.0));
    let mut rig = Rig::new(&[held]);
    rig.lift(rig.pawn, 0.5);
    let mut landings = 0;
    let mut peak = 0.0_f32;
    for _ in 0..40 {
        rig.host_tick(Press::Nothing);
        let landed = landings_of(rig.pawn, &rig.movement_events);
        rig.frame(0.0);
        let shown = back(&rig.last_shown());
        if landings + landed == 0 {
            assert_eq!(shown, 0.0, "nothing in the air");
        } else if landed > 0 {
            assert!((shown - 0.04).abs() < EPS, "whole on the tick it lands");
        }
        landings += landed;
        peak = peak.max(shown);
    }
    assert_eq!(landings, 1);
    assert!((peak - 0.04).abs() < EPS, "{peak}");
}

#[test]
fn another_pawns_landing_kicks_nothing() {
    let held = weapon(150, 200).with(landing_kick(delta(-0.04, 0.0), 1.0));
    let mut rig = Rig::new(&[held]);
    let (other, _) = rig.spawn_pawn(&vaulter(420.0), 1);
    // The sim emits a landing for the pawn it drives as its own, so drive the
    // other one, and give its emissions to a frame that follows ours.
    rig.follow(other);
    rig.lift(other, 0.5);
    for _ in 0..40 {
        rig.host_tick(Press::Nothing);
    }
    rig.follow(rig.pawn);
    assert_eq!(landings_of(other, &rig.movement_events), 1);
    assert_eq!(landings_of(rig.pawn, &rig.movement_events), 0);
    rig.frame(0.0);
    assert_eq!(rig.motion.offset(), Default::default());
}

#[test]
fn sustained_fire_kick_is_bounded_and_settles() {
    let pose = delta(-0.03, 1.5);
    let gap_s = FASTEST_DEV_SHOT_GAP_MS as f32 / 1000.0;
    for hz in FRAME_RATES_HZ {
        let frame_s = 1.0 / hz as f32;
        let mut state = Kick::default();
        let mut shots = 0;
        let mut peak = 0.0_f32;
        // Ten seconds of it.
        for frame in 0..10 * hz {
            let due = (frame as f32 * frame_s / gap_s) as u32 + 1;
            let shown = state.advance(due - shots, kick(pose, 18.0), frame_s);
            shots = due;
            for (offset, one) in axes(shown).into_iter().zip(axes(pose)) {
                assert!(
                    offset.abs() <= 1.5 * one.abs() && offset * one >= 0.0,
                    "{hz} Hz, frame {frame}: {offset} of {one}"
                );
            }
            peak = peak.max(shown.rotation.pitch);
        }
        assert_eq!(shots, 125);
        assert_eq!(peak, 1.5 * 1.5, "{hz} Hz: it does stack to the bound");

        let mut last = peak;
        let mut frames = 0;
        while state != Kick::default() {
            let shown = state.advance(0, kick(pose, 18.0), frame_s);
            assert!(shown.rotation.pitch <= last, "{hz} Hz: only comes back");
            last = shown.rotation.pitch;
            frames += 1;
            if frames as f32 * frame_s > 0.5 {
                assert!(last < 0.02, "{hz} Hz: {last} half a second on");
            }
            assert!(frames < 2 * hz, "{hz} Hz: exactly at rest within 2 s");
        }
    }
}

#[test]
fn kick_settles_the_same_at_every_frame_rate() {
    let pose = delta(-0.03, 1.5);
    let (tension, second_s) = (9.0_f32, 0.1);
    // Two kicks a tenth of a second apart, under the bound, solved whole.
    let one = |t: f32| (1.0 + tension * t) * (-tension * t).exp();
    for hz in FRAME_RATES_HZ {
        let dt = 1.0 / hz as f32;
        let mut state = Kick::default();
        state.advance(1, kick(pose, tension), 0.0);
        let frames = |seconds: f32| (seconds * hz as f32).floor() as u32;
        for _ in 0..frames(0.3) {
            state.advance(0, kick(pose, tension), dt);
        }
        let rest_s = 0.3 - frames(0.3) as f32 * dt;
        state.advance(0, kick(pose, tension), rest_s);
        state.advance(1, kick(pose, tension), 0.0);
        for _ in 0..frames(second_s) {
            state.advance(0, kick(pose, tension), dt);
        }
        let shown = state.advance(
            0,
            kick(pose, tension),
            second_s - frames(second_s) as f32 * dt,
        );
        let expected = pose.scaled(one(0.3 + second_s) + one(second_s));
        assert!(near(shown, expected, 1.0e-4), "{hz} Hz: {shown:?}");
    }
}

#[test]
fn kick_never_pulls_in_what_a_stronger_one_left() {
    let mut state = Kick::default();
    let strong = delta(-0.2, 10.0);
    let weak = delta(-0.01, -1.0);
    assert_eq!(state.advance(1, kick(strong, 10.0), 0.0), strong);
    // Along the leftover it adds nothing past it; against it, its own delta.
    let after = state.advance(1, kick(weak, 200.0), 0.0);
    assert_eq!(after, delta(-0.2, 9.0));
    // However the two disagree on direction and tension, neither carries an
    // axis past what the first one left or the bound of the second.
    for (first, second) in [(10.0, 200.0), (200.0, 0.1), (18.0, 18.0)] {
        let mut state = Kick::default();
        state.advance(1, kick(strong, first), 0.0);
        for frame in 0..600 {
            let events = u32::from(frame > 10 && frame % 7 == 0);
            let shown = state.advance(events, kick(weak, second), 1.0 / 240.0);
            assert!((-0.2..=0.015).contains(&shown.position_from_center.forward));
            assert!(
                (-1.5..=10.0).contains(&shown.rotation.pitch),
                "{first}/{second}, frame {frame}: {}",
                shown.rotation.pitch
            );
        }
    }
}

#[test]
fn kick_survives_a_repoint() {
    let strong = fire_kick(delta(-0.1, 0.0), 6.0);
    for (label, next) in [
        ("unauthored", None),
        (
            "off",
            Some(ViewmodelMotionDescriptor {
                fire_kick: Some(ViewmodelMotionGroup::Off),
                ..Default::default()
            }),
        ),
        ("another", Some(fire_kick(delta(-0.01, 5.0), 60.0))),
    ] {
        // Neither transition takes any time: the model swaps in the next tick.
        let held = weapon(0, 0).with(strong);
        let second = Weapon {
            motion: next,
            ..weapon(0, 0)
        };
        let run = |select| {
            let mut rig = Rig::new(&[held, second]);
            let mut frames = rig.play_host(Press::Fire, &TICK_FRAMES);
            for tick in 0..120 {
                let press = if tick == 1 { select } else { Press::Nothing };
                frames.extend(rig.play_host(press, &TICK_FRAMES));
            }
            (rig.weapons[1], frames)
        };
        let (_, kept) = run(Press::Nothing);
        let (second, switched) = run(Press::Select(1));
        let swap = switched
            .iter()
            .position(|frame| frame.weapon == Some(second))
            .unwrap();
        assert!(back(&switched[swap - 1]) > 0.08, "{label}: still settling");
        for (frame, same) in switched.iter().zip(&kept) {
            assert_eq!(frame.offset, same.offset, "{label}: carries on");
        }
        assert_eq!(switched.last().unwrap().offset, Default::default());
    }
}
