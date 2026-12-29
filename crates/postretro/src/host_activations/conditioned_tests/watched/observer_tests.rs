// A client watching another player's pawn: the shipped record, drawn at the tick it
// names on any link, and the marks its clips pass.
// See: context/lib/networking.md §Presentation events vs. replicated state

use super::*;
use WeaponClipAction as Action;

/// The part of `record`'s clip that shows at `tick`; every body clip but `fire` is a
/// second long.
fn phase(record: &wire::WireWeaponAction, tick: f64) -> f32 {
    let ms = (tick - f64::from(record.start_tick)) * f64::from(DT) * 1000.0;
    (ms / f64::from(record.duration_ms)).clamp(0.0, 1.0) as f32
}

fn shows(record: &wire::WireWeaponAction) -> Action {
    match record.kind {
        wire::WireWeaponActionKind::PutAway => Action::PutAway,
        wire::WireWeaponActionKind::Draw => Action::Draw,
        wire::WireWeaponActionKind::Reload => Action::Reload,
        wire::WireWeaponActionKind::Strike(_) | wire::WireWeaponActionKind::Charge(_) => {
            panic!("no weapon here strikes or charges")
        }
    }
}

#[test]
fn an_observer_follows_the_record_on_delayed_and_lossy_links() {
    for (link, behind, late_end) in [(delayed(75), 8.0, 1), (lossy(), 24.0, 7)] {
        let mut watched = Watched::new(Cast::new(timed(300, 250)), LinkConfig::perfect());
        let watcher = watched.watch_and_settle(link);
        watched.watchers[watcher].clock = Clock::Behind(behind);
        watched.idle(30);
        watched.clear_logs();
        let since = watched.now();
        for (style, ms) in [(ReloadStyle::Magazine, 500), (ReloadStyle::PerShell, 320)] {
            watched.short(0, style, ms);
            watched.press(reloading(true), 90);
        }
        watched.press(selecting(1), 90);

        let actions = watched.actions_since(since);
        assert_eq!(actions.len(), 6, "a magazine, three shells and a switch");
        let log = &watched.watchers[watcher].log;
        for (index, (record, ended)) in actions.iter().enumerate() {
            let next = actions.get(index + 1).map(|(next, _)| next.start_tick);
            let through = next.unwrap_or(u32::MAX).min(*ended);
            for tick in record.start_tick..through {
                let (action, time) = log.at(tick).clip().expect("the action shows");
                assert_eq!(action, shows(record), "tick {tick} on {link:?}");
                let expected = phase(record, f64::from(tick));
                assert!(
                    (time - expected).abs() < 1e-3,
                    "{action:?} at {time} on tick {tick}, not {expected}"
                );
            }
            if next != Some(*ended) {
                // Known only to the snapshot that carries it.
                let after = log.at(ended + late_end).action();
                assert_ne!(
                    after,
                    Some(shows(record)),
                    "it outlives its end on {link:?}"
                );
            }
        }
        for mark in ["start", "early", "late", "end"] {
            assert_eq!(log.count(&format!("switch-origin/reload_{mark}")), 4);
            assert_eq!(log.count(&format!("switch-origin/putAway_{mark}")), 1);
            assert_eq!(log.count(&format!("switch-target/draw_{mark}")), 1);
        }
    }
}

/// Every mark of an action that ran out, and none past the cut of one that did not,
/// on every peer and at any frame rate.
#[test]
fn a_finished_action_pays_its_events_first() {
    let shell = ["start", "early", "late", "end"].map(|m| format!("switch-origin/reload_{m}"));
    for ticks_a_frame in [1, 2, 7, 25] {
        let mut watched = Watched::new(Cast::new(timed(300, 250)), LinkConfig::perfect());
        watched.watch_and_settle(delayed(75));
        watched.ticks_a_frame = ticks_a_frame;
        // Its 19 ticks a shell carry a fraction from each into the next.
        watched.short(0, ReloadStyle::PerShell, 320);
        watched.clear_logs();
        watched.press(reloading(true), 100);
        for (peer, log) in watched.peers() {
            let shells = [&shell[..], &shell[..], &shell[..]].concat();
            assert_eq!(
                log.heard("switch-origin/reload_"),
                shells,
                "{peer}, {ticks_a_frame} a frame"
            );
        }

        // The switch is pressed for the tick the reload completes on.
        let begun = watched.now();
        watched.short(0, ReloadStyle::Magazine, 500);
        let pressed = watched.press(reloading(true), 29);
        watched.press(selecting(1), 80);
        let actions = watched.actions_since(begun);
        assert_eq!(actions[0].0.start_tick, watched.applied(pressed));
        assert_eq!(actions[0].1, actions[1].0.start_tick, "both on one tick");
        for (peer, log) in watched.peers() {
            let heard = log.heard("switch-origin/");
            let last = &heard[heard.len() - 8..];
            assert_eq!(last[..4], shell, "{peer}, {ticks_a_frame} a frame");
            assert!(
                last[4..].iter().all(|mark| mark.contains("putAway")),
                "{last:?}"
            );
        }
    }
}

#[test]
fn a_cut_action_fires_nothing_later() {
    for ticks_a_frame in [1, 2, 7, 25] {
        let mut cast = Cast::new(timed(300, 250));
        cast.edit(0, |_, weapon| weapon.block_during_reload = Some(false));
        let mut watched = Watched::new(cast, LinkConfig::perfect());
        watched.watch_and_settle(delayed(75));
        watched.ticks_a_frame = ticks_a_frame;
        watched.short(0, ReloadStyle::Magazine, 1000);
        watched.clear_logs();
        watched.press(reloading(true), 40);
        watched.press(selecting(1), 100);
        for (peer, log) in watched.peers() {
            let heard = log.heard("switch-origin/reload");
            let expected = ["switch-origin/reload_start", "switch-origin/reload_early"];
            assert_eq!(heard, expected, "{peer}, {ticks_a_frame} a frame");
        }
    }
}

/// With no weapon naming a clip a body plays none, and its weapon changes on the same
/// tick as with them.
#[test]
fn without_clips_only_the_mount_waits() {
    let mounts = |cast: Cast| {
        let mut watched = Watched::new(cast, LinkConfig::perfect());
        watched.watch_and_settle(delayed(75));
        watched.clear_logs();
        watched.short(0, ReloadStyle::Magazine, 300);
        watched.press(reloading(true), 40);
        watched.press(firing(), 40);
        watched.press(selecting(1), 90);
        watched
    };
    let with = mounts(Cast::new(timed(300, 250)));
    let without = mounts(Cast::new(timed(300, 250)).without_clips());
    for ((peer, with), (_, without)) in with.peers().zip(without.peers()) {
        let hands = |log: &Log| -> Vec<_> {
            let frames = log.frames().iter();
            frames.map(|frame| (frame.tick, frame.weapon)).collect()
        };
        assert_eq!(hands(with), hands(without), "{peer}");
        assert!(with.frames().iter().any(|frame| frame.weapon == TARGET));
        for frame in without.frames() {
            assert_eq!(frame.layer, Default::default(), "{peer} at {}", frame.tick);
        }
    }
}

#[test]
fn no_mark_sounds_twice_on_one_machine() {
    let mut watched = Watched::new(Cast::new(timed(300, 250)), LinkConfig::perfect());
    watched.watch_and_settle(delayed(75));
    let far = watched.watch_and_settle(lossy());
    watched.watchers[far].clock = Clock::Behind(24.0);
    watched.idle(30);
    watched.clear_logs();
    watched.short(0, ReloadStyle::Magazine, 500);
    watched.press(reloading(true), 60);
    watched.press(firing(), 60);
    watched.press(selecting(1), 90);
    for (peer, log) in watched.peers() {
        let mut heard: Vec<_> = log.sounds().into_iter().map(|(_, sound)| sound).collect();
        let all = heard.len();
        heard.sort_unstable();
        heard.dedup();
        assert_eq!(heard.len(), all, "{peer}: {:?}", log.sounds());
        // Four marks on three clips, the two `fire` is long enough for, and the shot.
        assert_eq!(all, 15, "{peer}: {heard:?}");
    }
    // Its owner's view plays the same marks, and its body, drawn too, none.
    let mut heard = watched.owner.heard("");
    let all = heard.len();
    heard.sort_unstable();
    heard.dedup();
    assert_eq!((heard.len(), all), (14, 14), "{heard:?}");
    assert_eq!(watched.owner.keys(), [""; 0]);
    let receive = watched.fixture.receive.as_ref().unwrap();
    let netcode::NetEndpoint::Client { replication, .. } = &receive.endpoint else {
        panic!("the shooter is a client")
    };
    let bodies: Vec<_> = replication.presented_pawn_weapons().collect();
    assert_eq!(bodies.len(), 1);
    assert!(bodies[0].own);
}
