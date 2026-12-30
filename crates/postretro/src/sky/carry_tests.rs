// What the next level takes over from the one before it, by name, with calls and ramps still open.
// See: context/plans/in-progress/living-sky/index.md (Decisions, Control) · research.md (pins K6-K8)

use postretro_level_format::sky::SkySection;

use super::super::state::SkyControlCall;
use super::super::test_fixtures::{FRAME, close, level, limiter, play, sent, set};
use super::*;

/// A level that has run its calls, applied at `time`.
fn played(section: &SkySection, calls: Vec<SkyControlCall>, time: f64) -> SkyControls {
    let mut controls = SkyControls::for_level(section);
    // Its first frame.
    let _ = controls.present(0.0, &limiter(false));
    for call in calls {
        controls.queue(call);
    }
    controls.apply_pending(time);
    controls
}

/// What `controls` draws of its control `index` at `time`, limiter off.
fn drawn(controls: &mut SkyControls, index: usize, time: f64) -> f32 {
    let drawn = controls.present(time, &limiter(false)).expect("a sky");
    drawn.values[index]
}

#[test]
fn a_half_finished_blackout_goes_on_from_its_value() {
    let level = level(&[("power", 1.0)]);
    let old = played(&level, vec![set("power", 0.0, 6000.0)], 10.0);
    let mut next = carry(old, SkyControls::for_level(&level), 0.0);
    assert!(close(drawn(&mut next, 0, 13.0), 0.5));
    assert!(close(drawn(&mut next, 0, 14.5), 0.25));
    assert_eq!(drawn(&mut next, 0, 16.0), 0.0);
    assert_eq!(next.record().len(), 1, "a peer joining now draws it too");
}

#[test]
fn a_control_only_one_of_the_levels_uses_carries_nothing() {
    let old = played(&level(&[("power", 1.0)]), vec![set("power", 0.0, 0.0)], 1.0);
    let mut next = carry(old, SkyControls::for_level(&level(&[("dust", 0.3)])), 0.0);
    assert_eq!(drawn(&mut next, 0, 2.0), 0.3);
    assert!(next.record().is_empty());

    // A level with no sky between two passes nothing on.
    let old = played(&level(&[("power", 1.0)]), vec![set("power", 0.0, 0.0)], 1.0);
    let bare = carry(old, SkyControls::default(), 0.0);
    assert!(bare.controls.is_empty() && bare.record().is_empty());
    let mut after = carry(bare, SkyControls::for_level(&level(&[("power", 1.0)])), 0.0);
    assert_eq!(drawn(&mut after, 0, 3.0), 1.0);
}

// Two mods' levels may start one control at two values: the player saw the old.
#[test]
fn a_control_no_call_has_moved_keeps_its_value_over_the_next_levels_start() {
    let old = played(&level(&[("dust", 0.0)]), Vec::new(), 1.0);
    let mut next = carry(old, SkyControls::for_level(&level(&[("dust", 1.0)])), 0.0);
    assert_eq!(drawn(&mut next, 0, 1.0), 0.0);
    // The record says so, for a peer that knows only this level.
    let (name, moved) = &next.record()[0];
    assert_eq!((name.as_str(), moved.value_at(9.0)), ("dust", 0.0));
}

// Pin K6.
#[test]
fn a_play_under_way_finishes_in_the_next_level_on_the_same_map() {
    let level = level(&[("strike", 0.0)]);
    // A start whose map is not the first, or the carry could drop it unseen.
    let start = (1..)
        .map(f64::from)
        .find(|&time| super::super::state::map_of_play(time) % 2 == 1)
        .unwrap();
    let mut old = played(&level, vec![play("strike", 1000.0)], start);
    assert!(close(drawn(&mut old, 0, start + 0.5), 0.5));
    let mut next = carry(old, SkyControls::for_level(&level), 0.0);
    for share in [0.5, 0.75, 0.9] {
        let drawn = next
            .present(start + share, &limiter(false))
            .expect("a sky")
            .clone();
        assert!(close(drawn.streaks[0], share as f32));
        assert_eq!(drawn.plays[0] % 2, 1);
    }
    assert_eq!(drawn(&mut next, 0, start + 1.0), 0.0);
    assert_eq!(drawn(&mut next, 0, start + 60.0), 0.0);
}

// Pin K7.
#[test]
fn a_ramp_follows_its_name_where_the_levels_list_it_differently() {
    let from = level(&[("power", 1.0), ("dust", 0.2)]);
    let to = level(&[("dust", 0.2), ("clouds", 1.0), ("power", 1.0)]);
    let old = played(&from, vec![set("power", 0.0, 4000.0)], 0.0);
    let mut next = carry(old, SkyControls::for_level(&to), 0.0);
    let values = next.present(1.0, &limiter(false)).unwrap().values.clone();
    assert_eq!(values[..2], [0.2, 1.0]);
    assert!(close(values[2], 0.75));
    assert_eq!(drawn(&mut next, 2, 4.0), 0.0);
}

// Pin K8.
#[test]
fn a_call_made_before_the_swap_lands_after_it_unless_level_load_moves_the_control() {
    let level = level(&[("power", 1.0), ("dust", 0.0)]);
    let called = || {
        let mut old = played(&level, Vec::new(), 1.0);
        old.queue(set("power", 0.0, 2000.0));
        old
    };
    let mut next = carry(called(), SkyControls::for_level(&level), 0.0);
    assert_eq!(drawn(&mut next, 0, 5.0), 1.0, "the blackout starts here");
    assert!(close(drawn(&mut next, 0, 6.0), 0.5));

    let mut fresh = SkyControls::for_level(&level);
    fresh.queue(set("power", 0.6, 0.0));
    let mut next = carry(called(), fresh, 0.0);
    assert!(close(drawn(&mut next, 0, 5.0), 0.6), "`levelLoad` wins");
    assert!(close(drawn(&mut next, 0, 9.0), 0.6));

    // One on another control takes nothing from it.
    let mut fresh = SkyControls::for_level(&level);
    fresh.queue(set("dust", 1.0, 0.0));
    let mut next = carry(called(), fresh, 0.0);
    assert_eq!(drawn(&mut next, 1, 5.0), 1.0);
    assert!(close(drawn(&mut next, 0, 6.0), 0.5));
}

// A crossing that falls back to a loading screen restarts the script clock.
#[test]
fn a_clock_that_fell_back_moves_the_ramp_with_it_and_keeps_the_map() {
    let level = level(&[("power", 1.0), ("strike", 0.0)]);
    let calls = vec![set("power", 0.0, 4000.0), play("strike", 4000.0)];
    let mut old = played(&level, calls, 100.0);
    let before = old.present(101.0, &limiter(false)).unwrap().clone();
    let mut next = carry(old, SkyControls::for_level(&level), 101.0);
    let after = next.present(0.0, &limiter(false)).unwrap().clone();
    assert_eq!(after.plays, before.plays);
    for index in 0..2 {
        assert!(close(after.values[index], before.values[index]));
    }
    assert!(close(drawn(&mut next, 0, 1.0), 0.5));
}

// What the limiter has let a player see goes on with the control: the swap
// neither finishes a fade it held back nor starts its count of flashes over.
#[test]
fn a_fade_the_limiter_holds_back_goes_on_across_the_swap() {
    let level = level(&[("power", 1.0)]);
    let on = limiter(true);
    let mut old = SkyControls::for_level(&level);
    let _ = old.present(0.0, &on);
    old.finish_presentation(true);
    old.queue(set("power", 0.0, 0.0));
    old.apply_pending(FRAME);
    let held = old.present(FRAME, &on).unwrap().values[0];
    old.finish_presentation(true);
    assert!(held > 0.9 && held < 1.0);
    let mut next = carry(old, SkyControls::for_level(&level), 0.0);
    let after = next.present(2.0 * FRAME, &on).unwrap().values[0];
    assert!(after < held && after > held - 0.1, "{held} then {after}");
}

// A client goes on hearing the same host: the host's carried record repeats
// what this client already draws, and starts nothing over.
#[test]
fn a_client_that_crossed_takes_the_hosts_carried_record_as_a_repeat() {
    let level = level(&[("strike", 0.0)]);
    let mut host = SkyControls::for_level(&level);
    let mut client = SkyControls::for_level(&level);
    let receive = |client: &mut SkyControls, host: &SkyControls, now: f64| {
        let record = postretro_net::wire::decode(&sent(host)).unwrap();
        let record = crate::netcode::sky_controls_from_wire(record);
        client.intake_received(Some(record), Some(0.0), now);
    };
    receive(&mut client, &host, 0.0);
    host.queue(play("strike", 1000.0));
    host.apply_pending(1.0);
    receive(&mut client, &host, 1.1);

    let host = carry(host, SkyControls::for_level(&level), 0.0);
    let mut client = carry(client, SkyControls::for_level(&level), 0.0);
    receive(&mut client, &host, 1.4);
    assert!(close(client.controls[0].value_at(1.6), 0.5));
}

// A host that fell back sends its moved record; a client reloads that level, or
// joins there.
#[test]
fn a_peer_that_first_hears_a_moved_record_draws_the_ramp_and_no_play() {
    let level = level(&[("power", 1.0), ("strike", 0.0)]);
    let calls = vec![set("power", 0.0, 4000.0), play("strike", 4000.0)];
    let left = LeftSky {
        controls: played(&level, calls, 100.0),
        script_time: 101.0,
    };
    let mut host = left.go_on_in(SkyControls::for_level(&level));
    let mut client = SkyControls::for_level(&level);
    for time in [0.5, 1.5] {
        let record = postretro_net::wire::decode(&sent(&host)).unwrap();
        let record = crate::netcode::sky_controls_from_wire(record);
        client.intake_received(Some(record), Some(0.0), time);
        let ramp = drawn(&mut client, 0, time);
        assert!(
            close(ramp, drawn(&mut host, 0, time)) && ramp < 0.7,
            "{ramp}"
        );
        assert!(drawn(&mut host, 1, time) > 0.0, "the host's goes on");
        assert_eq!(drawn(&mut client, 1, time), 0.0);
    }
}
