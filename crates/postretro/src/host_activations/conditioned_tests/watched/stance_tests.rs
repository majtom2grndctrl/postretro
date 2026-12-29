// A melee pawn's stances as every peer draws them: with the weapon that applies them,
// and under a swing that began in another.
// See: context/lib/networking.md §Presentation events vs. replicated state

use serde_json::json;

use super::melee_cast::*;
use super::owner::Seen;
use super::*;
use crate::weapon_actions::melee_test_fixtures::{self as moves, Clip, moving, with};

fn view(seen: &Seen) -> Clip {
    moving(&seen.frame.view)
}

/// A blade whose slash runs long enough to join under, and is live late in it.
fn slow_slash() -> serde_json::Value {
    with(moves::blade(), |blade| {
        let slash = &mut blade["primary"]["steps"][0];
        moves::without(slash, "chain");
        slash["swingMs"] = json!(6000);
        slash["window"] = json!({ "startMs": 3000, "endMs": 3100 });
        let slash = slash.clone();
        blade["primary"]["steps"] = json!([slash]);
        blade["primary"]["recoveryMs"] = json!(6200);
    })
}

/// Pinned ordering P48. A swing starts in the high stance; low is selected before its
/// window; a client joins before the swing ends.
#[test]
fn a_swing_keeps_its_strike_through_a_change_of_stance_on_every_peer() {
    for link in links() {
        let mut watched = swordsman(Cast::melee(slow_slash(), moves::knife()), link);
        watched.clear_logs();
        let pressed = watched.next;
        let slash = watched.strike(swinging());
        watched.press(next_stance(), 20);
        let host_mode = |watched: &Watched| {
            let registry = watched.fixture.host.borrow();
            let blade = watched.fixture.host_weapon(0);
            let blade = registry.get_component::<WeaponComponent>(blade);
            blade.unwrap().applied_mode
        };
        watched.idle_until(|watched| host_mode(watched) == Some(1));
        assert!(
            watched.now() < slash.start_tick + 180,
            "fixture: selected before the window"
        );
        let joiner = watched.watch(link);
        watched.watchers[joiner].clock = Clock::Behind(WELL_BEHIND);
        watched.idle(360 + 100);

        let end = f64::from(slash.start_tick + 360 + END_HEARD);
        for (who, log) in watched.peers() {
            let drew = assert_swings(&who, log, "slash", &slash, f64::MAX);
            assert!(drew > 60, "{who} saw {drew} frames of it");
            assert_eq!(clips_from(log, end), [Some("low")], "{who}: then rests low");
        }
        assert_own_body(&watched, &["high", "slash", "low"], &[("slash", slash)]);
        for seen in &watched.owner.seen {
            let into = seen.at - f64::from(pressed);
            let expected = match into {
                0.0..360.0 => moves::at_tick(view(seen), "slash", into as f32, 360),
                _ => view(seen).unwrap().0 == "low",
            };
            assert!(expected, "the owner's view, {into} in: {:?}", view(seen));
        }

        watched.clear_logs();
        let pressed = watched.next;
        let rise = watched.strike(swinging());
        assert_eq!(
            rise.kind,
            wire::WireWeaponActionKind::Strike(wire::WireStrike {
                lane: 0,
                index: 0,
                mode: 2
            })
        );
        watched.idle(120);
        for (who, log) in watched.peers() {
            let drew = assert_swings(&who, log, "rise", &rise, f64::MAX);
            assert!(drew > 15, "{who} saw {drew} frames of it");
        }
        assert_own_body(&watched, &["low", "rise", "low"], &[("rise", rise)]);
        let risen = watched
            .owner
            .seen
            .iter()
            .find(|seen| seen.at == f64::from(pressed));
        assert!(moves::at_tick(view(risen.unwrap()), "rise", 0.0, 1));
    }
}

/// Pinned ordering P51. The pawn switches from a blade in its second stance to an axe in
/// its first, and back. The snapshot that names the axe is there well before the
/// presented tick reaches the switch.
#[test]
fn no_frame_draws_one_weapon_in_the_stance_of_another() {
    for link in links() {
        for (lower_ms, raise_ms) in [(0, 0), (150, 150)] {
            let mut cast = Cast::melee(moves::blade(), moves::knife());
            for slot in 0..2 {
                cast.edit(slot, |_, weapon| {
                    (weapon.lower_ms, weapon.raise_ms) = (lower_ms, raise_ms);
                });
            }
            let mut watched = swordsman(cast, link);
            watched.press(next_stance(), 120);
            let joiner = watched.watch_and_settle(link);
            watched.watchers[joiner].clock = Clock::Behind(WELL_BEHIND);
            watched.idle(60);
            watched.clear_logs();
            watched.idle(2);
            watched.press(to_axe(), 10);
            let named = watched.now();
            // The news is in every peer's hands and none has come to it.
            watched.idle(WELL_BEHIND as u32 - 12);
            for log in [&watched.watchers[0].log, &watched.watchers[joiner].log] {
                assert!(log.last().tick < f64::from(named) - 10.0, "fixture");
                assert_eq!(log.last().weapon, BLADE);
            }
            watched.idle(90);
            watched.press(to_blade(), 160);

            let label = format!("{lower_ms} ms on {link:?}");
            let own = ("the shooter's own".to_owned(), &watched.owner.body);
            for (who, log) in watched.peers().chain([own]) {
                let mut shown: Vec<_> = log
                    .frames()
                    .iter()
                    .map(|frame| (frame.weapon, body(frame).unwrap().0))
                    .collect();
                shown.dedup();
                assert_eq!(
                    shown,
                    [(BLADE, "low"), (AXE, "broad"), (BLADE, "low")],
                    "{who}, {label}"
                );
            }
            let mut seen: Vec<_> = watched
                .owner
                .seen
                .iter()
                .map(|seen| (seen.frame.weapon.as_deref(), view(seen).unwrap().0))
                .collect();
            seen.dedup();
            assert_eq!(
                seen,
                [(BLADE, "low"), (AXE, "broad"), (BLADE, "low")],
                "the owner's view, {label}"
            );
        }
    }
}

/// The shooter's own content may list fewer stances than the host's.
#[test]
fn a_stance_past_a_watchers_own_list_shows_the_weapons_own_pose() {
    let mut watched = swordsman(
        Cast::melee(moves::blade(), moves::knife()),
        LinkConfig::perfect(),
    );
    let content = watched.watchers[0].content.data_registry.clone();
    let mut entities = content.borrow().entities.clone();
    let blade = entities
        .iter_mut()
        .find(|entity| entity.canonical_name.as_deref() == BLADE);
    blade.unwrap().weapon.as_mut().unwrap().modes.truncate(1);
    content.borrow_mut().replace_entity_types(entities);
    watched.press(next_stance(), 120);
    let clip = |log: &Log| body(log.last()).unwrap().0;
    assert_eq!(clip(&watched.host.log), "low");
    assert_eq!(clip(&watched.watchers[0].log), "blade_idle");
}
