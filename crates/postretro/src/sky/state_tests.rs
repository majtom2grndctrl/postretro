// Script's calls on the host: what each leaves a control at, tick by tick.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, Control) · research.md (pins K1-K4)

use super::super::test_fixtures::{Peers, close, level, limiter, play, set};
use super::*;

const START: [(&str, f32); 2] = [("power", 1.0), ("strike", 0.0)];
const POWER: usize = 0;
const STRIKE: usize = 1;

fn controls() -> SkyControls {
    SkyControls::for_level(&level(&START))
}

/// `calls` queued together, applied at the tick starting at `time`.
fn apply(controls: &mut SkyControls, calls: impl IntoIterator<Item = SkyControlCall>, time: f64) {
    for call in calls {
        controls.queue(call);
    }
    controls.apply_pending(time);
}

fn at(controls: &SkyControls, control: usize, time: f64) -> f32 {
    controls.controls[control].value_at(time)
}

#[test]
fn a_call_waits_for_the_tick_and_ramps_from_where_the_control_stands() {
    let mut controls = controls();
    controls.queue(set("power", 0.0, 2000.0));
    assert_eq!(at(&controls, POWER, 5.0), 1.0, "queued, not applied");
    assert!(controls.record().is_empty());
    controls.apply_pending(5.0);
    assert!(close(at(&controls, POWER, 6.0), 0.5));
    apply(&mut controls, [set("power", 1.0, 1000.0)], 6.0);
    assert!(close(at(&controls, POWER, 6.0), 0.5), "no jump");
    assert!(close(at(&controls, POWER, 6.5), 0.75));
    assert_eq!(at(&controls, POWER, 60.0), 1.0);
}

// Pin K1.
#[test]
fn a_play_during_a_play_starts_over_and_rests_one_period_after_the_second() {
    let mut controls = controls();
    apply(&mut controls, [play("strike", 1000.0)], 1.0);
    assert!(close(at(&controls, STRIKE, 1.5), 0.5));
    apply(&mut controls, [play("strike", 1000.0)], 1.5);
    assert_eq!(at(&controls, STRIKE, 1.5), 0.0);
    assert!(close(at(&controls, STRIKE, 2.4), 0.9));
    assert_eq!(at(&controls, STRIKE, 2.5), 0.0);
}

// Pin K2.
#[test]
fn a_set_during_a_play_goes_on_from_its_value_and_stays() {
    let mut controls = controls();
    apply(&mut controls, [play("strike", 1000.0)], 1.0);
    apply(&mut controls, [set("strike", 0.9, 1000.0)], 1.5);
    assert!(close(at(&controls, STRIKE, 1.5), 0.5));
    assert!(close(at(&controls, STRIKE, 2.0), 0.7));
    assert!(close(at(&controls, STRIKE, 9.0), 0.9), "no return to 0");
}

// Pin K3.
#[test]
fn a_play_during_a_set_starts_from_0_and_the_ramps_target_never_lands() {
    let mut controls = controls();
    apply(&mut controls, [set("power", 0.6, 4000.0)], 1.0);
    apply(&mut controls, [play("power", 500.0)], 2.0);
    assert_eq!(at(&controls, POWER, 2.0), 0.0);
    assert!(close(at(&controls, POWER, 2.25), 0.5));
    for time in [2.5, 5.0, 60.0] {
        assert_eq!(at(&controls, POWER, time), 0.0);
    }
}

// Pin K4.
#[test]
fn two_plays_in_one_tick_start_one_streak() {
    for limiting in [true, false] {
        let mut peers = Peers::new(&level(&START));
        peers.limiting = limiting;
        peers.run(0.1);
        for _ in 0..2 {
            peers.host.queue(play("strike", 500.0));
        }
        let streaks: Vec<f32> = peers
            .watch(2.0)
            .iter()
            .map(|drawn| drawn[0].streaks[STRIKE])
            .collect();
        let lit = |streak: &f32| *streak > 0.0 && *streak < 1.0;
        let runs = streaks
            .windows(2)
            .filter(|pair| !lit(&pair[0]) && lit(&pair[1]))
            .count();
        assert_eq!(runs, 1, "limiter {limiting}");
    }
}

#[test]
fn calls_in_one_tick_build_on_each_other() {
    // The later of two ramps wins, from the value the tick began with.
    let mut two = controls();
    apply(
        &mut two,
        [set("power", 0.2, 1000.0), set("power", 0.0, 2000.0)],
        1.0,
    );
    assert_eq!(at(&two, POWER, 1.0), 1.0);
    assert!(close(at(&two, POWER, 2.0), 0.5));
    assert_eq!(at(&two, POWER, 3.0), 0.0);

    // A set to 1 with no period, then a ramp to 0, fades from 1.
    let mut lit = controls();
    apply(&mut lit, [set("power", 0.3, 0.0)], 1.0);
    assert_eq!(at(&lit, POWER, 1.0), 0.3, "no period lands at once");
    apply(
        &mut lit,
        [set("power", 1.0, 0.0), set("power", 0.0, 1000.0)],
        2.0,
    );
    assert_eq!(at(&lit, POWER, 2.0), 1.0);
    assert!(close(at(&lit, POWER, 2.5), 0.5));
}

#[test]
fn a_control_no_sky_here_uses_changes_nothing_and_goes_nowhere() {
    let mut controls = controls();
    apply(
        &mut controls,
        [set("dust", 1.0, 0.0), play("fog", 9.0)],
        1.0,
    );
    assert!(controls.record().is_empty());
    assert_eq!(at(&controls, POWER, 2.0), 1.0);

    let mut skyless = SkyControls::default();
    apply(&mut skyless, [set("power", 0.0, 0.0)], 1.0);
    assert!(skyless.record().is_empty() && skyless.controls.is_empty());
    assert!(skyless.present(1.0, &limiter(true)).is_none());
}

#[test]
fn the_record_names_each_moved_control_once_with_its_last_call() {
    let mut controls = controls();
    apply(&mut controls, [set("power", 0.0, 6000.0)], 1.0);
    apply(&mut controls, [play("power", 400.0)], 2.0);
    let last = SkyControlMove {
        path: SkyControlPath::Play,
        start_time: 2.0,
        period_ms: 400.0,
    };
    assert_eq!(controls.record(), [("power".to_owned(), last)]);
}

// `levelLoad` runs before the first tick, and the frame after it draws first.
#[test]
fn a_set_from_level_load_is_on_the_first_drawn_frame_limiter_on_or_off() {
    for limiting in [true, false] {
        let mut controls = controls();
        controls.queue(set("power", 0.0, 0.0));
        let drawn = controls.present(0.0, &limiter(limiting)).expect("a sky");
        assert_eq!(drawn.values[POWER], 0.0, "limiter {limiting}");
        // The next call waits for its tick like any other.
        controls.queue(set("power", 1.0, 0.0));
        let drawn = controls.present(0.016, &limiter(limiting)).expect("a sky");
        assert_eq!(drawn.values[POWER], 0.0, "limiter {limiting}");
    }
}

// The limiter bounds what is drawn; script's value and the record keep theirs.
#[test]
fn the_limiter_changes_neither_the_value_nor_the_record() {
    let records = [true, false].map(|limiting| {
        let mut peers = Peers::new(&level(&START));
        peers.limiting = limiting;
        peers.run(0.5);
        for call in 0..60 {
            peers.host.queue(set("power", (call % 2) as f32, 0.0));
            peers.host.queue(play("strike", 200.0));
            peers.step();
            assert_eq!(at(&peers.host, POWER, peers.time), (call % 2) as f32);
        }
        peers.host.queue(set("power", 0.0, 0.0));
        peers.step();
        assert_eq!(peers.drawn.values[POWER] > 0.0, limiting, "still fading");
        peers.host.record().to_vec()
    });
    assert_eq!(records[0], records[1]);
}

// Every peer names a play's map from its start time alone, and timed lightning
// must not keep landing on one.
#[test]
fn plays_at_even_spaces_use_every_map() {
    for maps in [2, 3] {
        for spacing in [0.25, 1.0, 4.0, 1.0 / 60.0, 5.55, 90.0] {
            let mut shown = vec![0; maps as usize];
            for play in 1..=60 {
                let map = map_of_play(f64::from(play) * spacing) % maps;
                shown[map as usize] += 1;
            }
            assert!(
                shown.iter().all(|&count| count >= 5),
                "{maps} maps every {spacing} s: {shown:?}"
            );
        }
    }
}
