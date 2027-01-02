//! A guest's own counts, limits and weapon readings, and what their own engine
//! shows for a pull before the host has heard of it.

use super::*;

const BOX: Spot = [160, 0];

fn armed() -> Coop {
    let mut map = room();
    add_point(&mut map, "shell_box", BOX, &[]);
    let source = mod_of("{ loadout: [shotgun, plasma], slots: 3 }", "");
    let mut coop = Coop::with(source, map, &[Some(1), Some(2)]);
    for (who, shells, slugs) in [(1, 10, 9), (2, 30, 4)] {
        coop.give(who, "shells", shells);
        coop.give(who, "slugs", slugs);
    }
    coop.frames(ROUND_TRIP);
    coop
}

/// Every guest's screen has their own counts, and the readings of the weapon
/// they hold.
#[track_caller]
fn assert_screens_agree(coop: &Coop, when: &str) {
    coop.assert_counts_agree(when);
    for who in [1, 2] {
        let (weapon, magazine) = coop.in_hand(who);
        let (loaded, feed) = match weapon.as_str() {
            "shotgun" => (Some(SlotValue::Number(magazine as f32)), "shells"),
            "plasma" => (None, "slugs"),
            other => panic!("player {who} holds `{other}`"),
        };
        assert_eq!(
            coop.slot(who, "player.ammo"),
            loaded,
            "{when}: player {who}"
        );
        let (count, max) = coop.carries(who, feed);
        let bar = ["player.ammoReserve", "player.ammoReserveMax"];
        let shown = bar.map(|slot| coop.number(who, slot));
        assert_eq!(shown, [count as f32, max as f32], "{when}: player {who}");
    }
}

#[test]
fn every_count_and_reading_on_a_guests_screen_is_the_hosts_and_their_own() {
    let mut coop = armed();
    assert_screens_agree(&coop, "given");

    let (_, loaded) = coop.in_hand(1);
    coop.pull(1);
    assert_eq!(coop.in_hand(1).1, loaded - 1, "fixture: a shot was fired");
    assert_screens_agree(&coop, "a shell spent");

    coop.tap(1, KeyCode::Digit2);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.in_hand(1).0, "plasma");
    assert_screens_agree(&coop, "switched");
    coop.pull(1);
    assert_eq!(coop.carries(1, "slugs").0, 7);
    assert_screens_agree(&coop, "slugs spent");

    coop.give(1, "cells", 1);
    coop.until("the cells refill", |coop| coop.carries(1, "cells").0 == 4);
    coop.frames(ROUND_TRIP);
    assert_screens_agree(&coop, "refilled");

    coop.stand(1, BOX);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.carries(1, "shells").0, 18);
    assert_screens_agree(&coop, "picked up");
}

#[test]
fn a_pull_the_count_cannot_pay_for_clicks_before_the_host_answers() {
    let mut coop = armed();
    coop.tap(1, KeyCode::Digit2);
    coop.frames(ROUND_TRIP);
    for (slugs, fires) in [(1, 0), (2, 1)] {
        coop.give(1, "slugs", slugs);
        coop.frames(ROUND_TRIP);
        coop.app(1).client_predicted_shots.clear();

        // The host's engine stands still, so nothing here is its answer.
        for down in [true, false] {
            coop.set_trigger(1, down);
            for _ in 0..3 {
                coop.frame_of(1);
            }
        }
        let shots = &coop.app(1).client_predicted_shots;
        let shown = (shots.kept_for_test(), shots.shown_fired_for_test());
        assert_eq!(shown, (1, fires), "with {slugs} slugs");
        coop.frames(ROUND_TRIP);
    }
    assert_eq!(
        coop.carries(1, "slugs").0,
        0,
        "the host let the second fire"
    );
}
