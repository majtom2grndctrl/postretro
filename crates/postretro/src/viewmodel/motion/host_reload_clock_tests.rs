// Tests: the client's clock over a replicated reload, on streams of samples no
// steadier than a real link makes them.

use postretro_foundation::ReloadStyle;

use super::super::motion_test_fixtures::{DIP_RIGHT, reload_dip};
use super::super::reload_dip::ReloadDip;
use super::super::signals::{Equip, StateTimer};
use super::*;
use crate::sound_events::ReloadSample;

const FRAME_S: f32 = 1.0 / 240.0;

fn hand() -> WeaponInHand {
    WeaponInHand {
        weapon: EntityId::from_raw(1),
        idle: true,
        equip: None,
        reload: None,
        switched_from: None,
    }
}

fn sample(progress: f32) -> ReloadSample {
    ReloadSample {
        weapon: EntityId::from_raw(1),
        wielded: true,
        style: ReloadStyle::PerShell,
        capacity: 8,
        active: true,
        progress,
        ammo: 2.0,
        reserve: Some(20.0),
    }
}

fn advance(clock: &mut HostReloadClock, progress: f32, frame_s: f32) -> Option<ReloadCycle> {
    clock.advance(
        Some(hand()),
        ReloadReading::Sample(sample(progress)),
        frame_s,
    )
}

/// A clock some way into a reload it has measured, and the last sample it saw.
fn measured() -> (HostReloadClock, f32) {
    let mut clock = HostReloadClock::default();
    let mut progress = 0.0;
    for frame in 0..120 {
        progress = (frame / 8) as f32 * 8.0 * FRAME_S / 1.5;
        advance(&mut clock, progress, FRAME_S);
    }
    (clock, progress)
}

#[test]
fn clock_runs_smoothly_over_an_irregular_stream() {
    // Seconds between the host's snapshots and each one's delay: steady, late
    // by turns, arriving in bunches, and with runs of them lost.
    type Delay = fn(usize) -> Option<f32>;
    let streams: [(&str, Delay); 4] = [
        ("steady", |_| Some(0.05)),
        ("jittered", |at| {
            Some([0.045, 0.1, 0.06, 0.09, 0.05][at % 5])
        }),
        ("bunched", |at| Some(0.05 + (3 - at % 4) as f32 / 30.0)),
        ("lossy", |at| (at % 7 < 4).then_some(0.05)),
    ];
    for length_s in [0.45, 1.5, 6.0] {
        for (stream, delay) in streams {
            let label = format!("{stream}, {length_s} s");
            let mut arrivals: Vec<(f32, f32)> = (0..)
                .map(|at| (at, at as f32 / 30.0))
                .take_while(|(_, sent_s)| *sent_s <= length_s)
                .filter_map(|(at, sent_s)| Some((sent_s + delay(at)?, sent_s / length_s)))
                .collect();
            // A later snapshot replaces an earlier one that it overtakes.
            arrivals.sort_by(|a, b| a.0.total_cmp(&b.0));
            let started_s = arrivals
                .iter()
                .find(|(_, progress)| *progress < 1.0)
                .unwrap()
                .0;

            let mut clock = HostReloadClock::default();
            let mut last: Option<f32> = None;
            let mut measured_s = 0.0;
            let mut at_s = 0.0;
            while at_s < length_s + 0.3 {
                let newest = arrivals
                    .iter()
                    .take_while(|(arrival_s, _)| *arrival_s <= at_s)
                    .map(|(_, progress)| *progress)
                    .reduce(f32::max);
                if let Some(newest) = newest {
                    let shown = advance(&mut clock, newest, FRAME_S).unwrap();
                    if let Some(last) = last {
                        let step = shown.progress - last;
                        assert!(!shown.begins, "{label}: one cycle");
                        assert!(step >= 0.0, "{label}: went back by {step} at {at_s} s");
                        assert!(
                            step > 0.0 || shown.progress == 1.0,
                            "{label}: stopped at {last}, {at_s} s"
                        );
                        // Twice the measured rate, and that a third high at
                        // worst while there is little to measure.
                        let bound = 2.7 * FRAME_S / length_s.min(2.0) + 1.0e-5;
                        assert!(step <= bound, "{label}: leapt by {step} at {at_s} s");
                    } else {
                        assert_eq!(shown.progress, newest, "{label}: starts on the sample");
                    }
                    if at_s - started_s > length_s / 3.0 {
                        let host = ((at_s - 0.05) / length_s).min(1.0);
                        let behind_s = (host - shown.progress) * length_s;
                        assert!(
                            behind_s.abs() < 0.15,
                            "{label}: {behind_s} s behind at {at_s} s"
                        );
                    }
                    last = Some(shown.progress);
                    measured_s = shown.length_s;
                }
                at_s += FRAME_S;
            }
            assert_eq!(last, Some(1.0), "{label}: reaches the end and waits there");
            // Off by no more than one packet's delay against another's.
            assert!(
                (measured_s - length_s).abs() < 0.15,
                "{label}: measured {measured_s} s"
            );
        }
    }
}

#[test]
fn clock_with_one_sample_moves_a_little_then_waits() {
    for joined_at in [0.0, 0.6] {
        let mut clock = HostReloadClock::default();
        let first = advance(&mut clock, joined_at, FRAME_S).unwrap();
        assert_eq!((first.progress, first.begins), (joined_at, true));
        let mut last = first.progress;
        for _ in 0..20 {
            let shown = advance(&mut clock, joined_at, FRAME_S).unwrap();
            assert!(shown.progress > last, "moves before any rate is known");
            last = shown.progress;
        }
        for _ in 0..2400 {
            last = advance(&mut clock, joined_at, FRAME_S).unwrap().progress;
        }
        assert!((last - joined_at - MAX_ASSUMED_LEAD).abs() < 1.0e-5);
    }
}

#[test]
fn clock_runs_on_through_a_stalled_stream_to_the_end() {
    let (mut clock, stalled_at) = measured();
    let mut frames = 0;
    while advance(&mut clock, stalled_at, FRAME_S).unwrap().progress < 1.0 {
        frames += 1;
    }
    let ran_s = frames as f32 * FRAME_S;
    assert!((ran_s - (1.0 - stalled_at) * 1.5).abs() < 0.1, "{ran_s} s");
    for _ in 0..240 {
        assert_eq!(
            advance(&mut clock, stalled_at, FRAME_S).unwrap().progress,
            1.0
        );
    }
}

#[test]
fn clock_holds_through_a_pause_even_as_a_sample_lands() {
    let (mut clock, progress) = measured();
    let held = advance(&mut clock, progress, 0.0).unwrap().progress;
    for landing in [progress + 0.02, progress + 0.3] {
        assert_eq!(advance(&mut clock, landing, 0.0).unwrap().progress, held);
    }
    let resumed = advance(&mut clock, progress + 0.3, FRAME_S).unwrap();
    assert!(resumed.progress > held && resumed.progress < held + 0.02);
}

#[test]
fn sample_that_falls_back_begins_the_next_shell_at_the_rate_already_measured() {
    let (mut clock, progress) = measured();
    let before = advance(&mut clock, progress, FRAME_S).unwrap();
    let nudged = advance(&mut clock, progress - 0.04, FRAME_S).unwrap();
    assert!(!nudged.begins && nudged.progress > before.progress);

    // It may even begin ahead of where the clock stood.
    let (mut clock, _) = measured();
    let next = advance(&mut clock, 0.03, FRAME_S).unwrap();
    assert_eq!((next.progress, next.begins), (0.03, true));
    assert!((next.length_s - before.length_s).abs() < 0.01);
    let mut last = next.progress;
    for _ in 0..48 {
        let shown = advance(&mut clock, 0.03, FRAME_S).unwrap();
        assert!(shown.progress > last && !shown.begins);
        last = shown.progress;
    }
    assert!(
        last > 0.03 + MAX_ASSUMED_LEAD,
        "a measured rate needs no limit"
    );
}

#[test]
fn flag_up_at_full_progress_starts_nothing() {
    let mut clock = HostReloadClock::default();
    for _ in 0..10 {
        assert_eq!(advance(&mut clock, 1.0, FRAME_S), None);
    }
    // The echo of a completion, after the flag fell.
    let (mut clock, _) = measured();
    let idle = ReloadReading::Sample(ReloadSample {
        active: false,
        ..sample(0.0)
    });
    assert_eq!(clock.advance(Some(hand()), idle, FRAME_S), None);
    assert_eq!(advance(&mut clock, 1.0, FRAME_S), None);
    // The next reload is one all the same.
    assert!(advance(&mut clock, 0.0, FRAME_S).unwrap().begins);
}

#[test]
fn mixed_reading_runs_on_only_while_the_same_weapon_stays_in_hand() {
    let (mut clock, progress) = measured();
    let mut last = advance(&mut clock, progress, FRAME_S).unwrap().progress;
    for _ in 0..24 {
        let shown = clock
            .advance(Some(hand()), ReloadReading::Mixed, FRAME_S)
            .unwrap();
        assert!(shown.progress > last);
        last = shown.progress;
    }

    let lowering = WeaponInHand {
        equip: Some(Equip {
            phase: EquipPhase::Lowering,
            timer: StateTimer {
                total_ms: 150,
                remaining_ms: 100,
                elapsed_sub_ms: 0.0,
            },
        }),
        ..hand()
    };
    let other = WeaponInHand {
        weapon: EntityId::from_raw(2),
        ..hand()
    };
    for in_hand in [None, Some(lowering), Some(other)] {
        let mut clock = clock;
        assert_eq!(clock.advance(in_hand, ReloadReading::Mixed, FRAME_S), None);
        assert_eq!(clock, HostReloadClock::default(), "{in_hand:?} ends it");
    }
    assert_eq!(
        HostReloadClock::default().advance(Some(hand()), ReloadReading::Mixed, FRAME_S),
        None,
        "and starts nothing"
    );
}

#[test]
fn sample_the_slot_test_refuses_ends_the_clock_and_starts_none() {
    let (running, _) = measured();
    let other_slot = ReloadSample {
        weapon: EntityId::from_raw(2),
        ..sample(0.4)
    };
    let switching_away = ReloadSample {
        wielded: false,
        ..sample(0.4)
    };
    for mut clock in [running, HostReloadClock::default()] {
        for refused in [
            ReloadReading::Sample(other_slot),
            ReloadReading::Sample(switching_away),
            ReloadReading::Absent,
        ] {
            assert_eq!(clock.advance(Some(hand()), refused, FRAME_S), None);
            assert_eq!(clock, HostReloadClock::default());
        }
    }
}

#[test]
fn reload_soon_after_a_cancelled_one_dips_without_a_step() {
    let group = reload_dip(0.2, 0.2).reload_dip.unwrap();
    let length_s = 0.45;
    // The shot that cancels lands mid-shell; the next reload follows inside the
    // release, just past it, and well past it.
    for wait_s in [0.05, 0.12, 0.2] {
        let mut clock = HostReloadClock::default();
        let mut dip = ReloadDip::default();
        let mut last = 0.0;
        let mut highest = 0.0_f32;
        let mut run = |clock: &mut HostReloadClock, seconds: f32, active: bool| {
            for frame in 0..(seconds / FRAME_S) as u32 {
                // Eight frames a snapshot.
                let progress = (frame / 8 * 8) as f32 * FRAME_S / length_s;
                let reading = ReloadReading::Sample(ReloadSample {
                    active,
                    ..sample(progress)
                });
                let cycle = clock.advance(Some(hand()), reading, FRAME_S);
                let right = dip
                    .advance(cycle, group, FRAME_S)
                    .position_from_center
                    .right;
                let weight = right / DIP_RIGHT;
                // The clock's fastest over the ease-in: 2.7 times the host's
                // rate, and a smoothstep's steepest slope is 1.5.
                let bound = 1.5 * 2.7 * FRAME_S / (0.2 * length_s);
                assert!(
                    (weight - last).abs() <= bound,
                    "{wait_s} s, frame {frame}: {last} to {weight}"
                );
                last = weight;
                highest = highest.max(weight);
            }
            highest
        };
        assert!(run(&mut clock, 0.225, true) > 0.95, "dips in full");
        run(&mut clock, wait_s, false);
        run(&mut clock, 0.4, true);
    }
}
