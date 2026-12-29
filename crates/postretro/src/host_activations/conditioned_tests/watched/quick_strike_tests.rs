// A connected player's quick melee over the rifle in hand: what their own view draws,
// and what everyone else sees of it.
// See: context/lib/networking.md §Presentation events vs. replicated state

use serde_json::json;

use super::melee_cast::*;
use super::*;
use crate::weapon_actions::melee_test_fixtures::{self as moves, moving, with, without};

/// The knife, which sounds as it swings.
fn heard_knife() -> serde_json::Value {
    with(moves::knife(), |knife| {
        knife["sounds"] = json!({ "fire": "knife/swing" });
    })
}

/// The rifle in hand and `knife` for quick melee, before a stab.
fn rifleman(knife: serde_json::Value, link: LinkConfig) -> Watched {
    let mut watched = swordsman(Cast::melee(moves::blade(), knife), link);
    watched.press(selecting(RIFLE_SLOT), 120);
    assert_eq!(watched.host.log.last().weapon, RIFLE, "fixture");
    watched.clear_logs();
    watched
}

#[test]
fn a_quick_stab_shows_on_every_body_with_the_rifle_still_in_its_hand() {
    for link in links() {
        let mut watched = rifleman(heard_knife(), link);
        let stab = watched.strike(stabbing());
        assert_eq!(
            stab.kind,
            wire::WireWeaponActionKind::Strike(wire::WireStrike {
                lane: 2,
                index: 0,
                mode: 0
            })
        );
        watched.idle(120);
        for (who, log) in watched.peers() {
            let drew = assert_swings(&who, log, "stab", &stab, f64::MAX);
            assert!(drew >= 8, "{who} saw {drew} frames of it");
            assert!(log.frames().iter().all(|frame| frame.weapon == RIFLE));
            let after = f64::from(stab.start_tick + moves::STAB + END_HEARD);
            assert_eq!(clips_from(log, after), [Some("rifle_rest")], "{who}");
        }
        let own = &watched.owner.body;
        assert!(own.frames().iter().all(|frame| frame.weapon == RIFLE));
        let clips = ["rifle_rest", "stab", "rifle_rest"];
        assert_own_body(&watched, &clips, &[("stab", stab)]);
    }
}

// Regression: an observer took a quick strike's cue for a shot of the weapon in hand,
// and played that weapon's `fire` clip where the strike had no body clip of its own. One
// of no length has no record either, so nothing but its cue tells of it.
#[test]
fn a_quick_stab_plays_no_fire_clip_of_the_rifle_on_any_body() {
    for (link, swing_ms) in links()
        .into_iter()
        .flat_map(|link| [(link, 200), (link, 0)])
    {
        let knife = with(heard_knife(), |knife| {
            let stab = &mut knife["primary"]["steps"][0];
            without(stab, "body");
            stab["swingMs"] = json!(swing_ms);
            if swing_ms == 0 {
                stab["window"] = json!({ "startMs": 0, "endMs": 0 });
            }
        });
        let mut watched = rifleman(knife, link);
        let since = watched.now();
        watched.press(stabbing(), 160);
        let recorded = watched.actions_since(since).len();
        assert_eq!(recorded, usize::from(swing_ms > 0), "fixture");
        let heard = watched.watchers[0].log.count("knife/swing");
        assert_eq!(heard, 1, "fixture: the watcher hears the stab");
        for (who, log) in watched.peers() {
            assert_eq!(clips_from(log, 0.0), [Some("rifle_rest")], "{who}");
        }
        assert_own_body(&watched, &["rifle_rest"], &[]);
        // A real shot still plays it.
        watched.clear_logs();
        watched.press(firing(), 100);
        let log = &watched.watchers[0].log;
        assert!(clips_from(log, 0.0).contains(&Some("rifle_shot")));
    }
}

// The switch takes no time, so the pawn never shows one that would cover the stab.
#[test]
fn an_instant_switch_ends_the_stab_on_every_body() {
    for link in links() {
        let mut watched = rifleman(heard_knife(), link);
        watched.press(stabbing(), 5);
        watched.press(to_blade(), 120);
        assert_eq!(watched.host.log.last().weapon, BLADE, "fixture");
        for (who, log) in watched.peers() {
            let shown = |frame: &Drawn| body(frame).map(|(clip, _)| clip);
            let (blade, rifle): (Vec<_>, Vec<_>) =
                log.frames().iter().partition(|frame| frame.weapon == BLADE);
            let stabs = rifle.iter().filter(|frame| shown(frame) == Some("stab"));
            let stabs = stabs.count() as u32;
            assert!((1..moves::STAB).contains(&stabs), "{who} saw {stabs} of it");
            assert!(
                blade.iter().all(|frame| shown(frame) == Some("high")),
                "{who}"
            );
        }
    }
}

/// On the connected owner's own screen, from the press and with no host's answer in it.
#[test]
fn the_owner_draws_the_knife_for_its_swing_and_then_the_rifle_again() {
    for link in links() {
        for viewmodel in [true, false] {
            let knife = with(heard_knife(), |knife| {
                if !viewmodel {
                    without(knife, "viewmodel");
                }
            });
            let mut watched = rifleman(knife, link);
            let pressed = watched.press(stabbing(), 60);
            for seen in &watched.owner.seen {
                let into = seen.at - f64::from(pressed);
                let clip = moving(&seen.frame.view);
                let weapon = seen.frame.weapon.as_deref();
                let expected = if viewmodel && into < f64::from(moves::STAB) {
                    weapon == Some(KNIFE) && moves::at_tick(clip, "stab", into as f32, moves::STAB)
                } else {
                    weapon == RIFLE && clip.is_some_and(|(clip, _)| clip == "rifle_rest")
                };
                assert!(expected, "{into} in: {weapon:?} shows {clip:?}, {link:?}");
            }
            // It makes way for the knife, or shows the blow itself.
            let height = |seen: &owner::Seen| seen.frame.moved.w_axis.y;
            let up = height(&watched.owner.seen[0]);
            let lowest = watched.owner.seen.iter().map(height).fold(up, f32::min);
            assert!(up - lowest > 0.1, "{viewmodel}: {up} to {lowest}");
        }
    }
}
