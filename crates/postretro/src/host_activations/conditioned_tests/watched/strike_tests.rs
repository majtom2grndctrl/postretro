// A melee pawn's swing as every peer draws it: on the ticks the host's record names,
// for one already watching, for one that joins under it, and for one that hears late.
// See: context/lib/networking.md §Presentation events vs. replicated state

use serde_json::json;

use super::melee_cast::*;
use super::*;
use crate::weapon_actions::melee_test_fixtures::{self as moves, with};

/// Six seconds, so that a client can ask to join under it and still see it swing.
const LONG_MS: u32 = 6000;

fn long_swing() -> serde_json::Value {
    with(moves::blade(), |blade| {
        let slash = &mut blade["primary"]["steps"][0];
        slash["swingMs"] = json!(LONG_MS);
        moves::without(slash, "chain");
        blade["primary"]["recoveryMs"] = json!(LONG_MS);
        let slash = slash_only(blade);
        blade["primary"]["steps"] = slash;
    })
}

fn slash_only(blade: &serde_json::Value) -> serde_json::Value {
    json!([blade["primary"]["steps"][0]])
}

#[test]
fn a_strike_shows_on_every_peer_from_the_tick_its_record_names() {
    for link in links() {
        let mut watched = swordsman(Cast::melee(long_swing(), moves::knife()), link);
        watched.clear_logs();
        let strike = watched.strike(swinging());
        assert_eq!(strike.duration_ms, LONG_MS);
        assert_eq!(
            strike.kind,
            wire::WireWeaponActionKind::Strike(wire::WireStrike {
                lane: 0,
                index: 0,
                mode: 1
            })
        );
        watched.idle(20);
        let joiner = watched.watch(link);
        watched.watchers[joiner].clock = Clock::Behind(WELL_BEHIND);
        watched.idle(LONG_MS * 60 / 1000 + 200);

        let ticks = f64::from(LONG_MS * 60 / 1000);
        for (who, log) in watched.peers() {
            let drew = assert_swings(&who, log, "slash", &strike, f64::MAX);
            assert!(drew > 60, "{who} saw {drew} frames of it");
            let end = f64::from(strike.start_tick + END_HEARD) + ticks;
            assert_eq!(clips_from(log, end), [Some("high")], "{who}: then rests");
        }
        assert_own_body(&watched, &["high", "slash", "high"], &[("slash", strike)]);
        let log = &watched.watchers[joiner].log;
        let first = &log.frames()[0];
        assert!(
            first.tick > f64::from(strike.start_tick),
            "it joined under way"
        );
        assert_eq!(first.layer.blend().unwrap().weight(), 1.0, "with no fade");
        assert_eq!(log.count("slash_start"), 0, "nor what it missed");
        assert_eq!(log.count("slash_end"), 1);
        for log in [&watched.watchers[0].log, &watched.host.log] {
            assert_eq!([log.count("slash_start"), log.count("slash_end")], [1, 1]);
        }
    }
}

#[test]
fn a_combo_shows_each_strike_in_turn_and_its_last_frames_are_the_strikes_end() {
    for link in links() {
        let mut watched = swordsman(Cast::melee(moves::blade(), moves::knife()), link);
        watched.clear_logs();
        let since = watched.now();
        watched.press(swinging(), moves::SLASH_CHAINS);
        watched.press(swinging(), 160);
        let strikes = watched.actions_since(since);
        let [(slash, cut), (chop, ended)] = strikes[..] else {
            panic!("two strikes: {strikes:?}")
        };
        assert_eq!(cut, chop.start_tick);
        assert_eq!(ended, chop.start_tick + moves::CHOP, "to its whole length");
        for (who, log) in watched.peers() {
            let ran = assert_swings(&who, log, "slash", &slash, f64::from(cut));
            assert!(ran >= 10, "{who}: {ran} frames of the slash");
            let ran = assert_swings(&who, log, "chop", &chop, f64::MAX);
            assert!(ran >= 30, "{who}: {ran} frames of the chop");
        }
        let swings = [("slash", slash), ("chop", chop)];
        assert_own_body(&watched, &["high", "slash", "chop", "high"], &swings);
    }
}

#[test]
fn a_switch_under_a_swing_ends_it_everywhere_as_the_next_weapon_comes_up() {
    for link in links() {
        let mut watched = swordsman(Cast::melee(moves::blade(), moves::knife()), link);
        watched.clear_logs();
        let since = watched.now();
        watched.press(swinging(), 8);
        watched.press(to_axe(), 200);
        let strikes = watched.actions_since(since);
        assert_eq!(strikes.len(), 1, "{strikes:?}");
        let (slash, cut) = strikes[0];
        assert!(cut < slash.start_tick + moves::SLASH, "fixture: cut short");
        for (who, log) in watched.peers() {
            assert_swings(&who, log, "slash", &slash, f64::from(cut));
            for frame in log.frames() {
                let clip = body(frame).unwrap().0;
                let of_its_own = match clip {
                    "high" | "slash" => frame.weapon == BLADE,
                    "broad" => frame.weapon == AXE,
                    _ => false,
                };
                assert!(of_its_own, "{who}: `{clip}` on {:?}", frame.weapon);
            }
            assert_eq!(body(log.last()).unwrap().0, "broad", "{who}");
        }
        assert_own_body(&watched, &["high", "slash", "broad"], &[("slash", slash)]);
    }
}

// Regression: the slash is over for the weapon once its chain opens, and the host
// ended nothing on a vault from there on, so every other screen swung to the end.
#[test]
fn a_vault_after_the_strike_is_over_ends_the_swing_on_every_other_peer() {
    const INTO: u32 = moves::SLASH_CHAINS + 3;
    for link in links() {
        let mut watched = swordsman(Cast::melee(moves::blade(), moves::knife()), link);
        watched.clear_logs();
        let since = watched.now();
        let vaults = watched.next + INTO;
        watched.fixture.vault_ticks = Some(vaults..vaults + 30);
        watched.press(swinging(), 160);
        let strikes = watched.actions_since(since);
        let [(slash, cut)] = strikes[..] else {
            panic!("one strike: {strikes:?}")
        };
        assert_eq!(cut, watched.applied(vaults), "{link:?}");
        assert!(cut < slash.start_tick + moves::SLASH, "fixture: cut short");
        for (who, log) in watched.peers() {
            assert_swings(&who, log, "slash", &slash, f64::from(cut));
            let after = f64::from(cut + END_HEARD);
            assert_eq!(clips_from(log, after), [Some("high")], "{who}: then rests");
        }
    }
}

/// The host cannot let the pawn attack on the press's tick, which its owner hears of
/// with the swing under way.
#[test]
fn a_strike_the_host_refuses_ends_in_its_owners_view_and_shows_nowhere_else() {
    for link in links() {
        let mut watched = swordsman(Cast::melee(long_swing(), moves::knife()), link);
        watched.clear_logs();
        let pressed = watched.next;
        watched.fixture.vault_ticks = Some(pressed..pressed + 1);
        watched.press(swinging(), 150);
        let view = |seen: &super::owner::Seen| {
            let clip = crate::weapon_actions::melee_test_fixtures::moving(&seen.frame.view);
            clip.map(|(clip, _)| clip)
        };
        let mut shown: Vec<_> = watched.owner.seen.iter().map(view).collect();
        shown.dedup();
        assert_eq!(shown, [Some("slash"), Some("high")], "{link:?}");
        assert_eq!(watched.actions_since(0), []);
        for (who, log) in watched.peers() {
            assert_eq!(clips_from(log, 0.0), [Some("high")], "{who}");
        }
        assert_own_body(&watched, &["high"], &[]);
    }
}
