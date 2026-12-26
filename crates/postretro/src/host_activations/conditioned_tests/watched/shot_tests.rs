// Shots against the record: `fire` starts with its sound on a client, on the drawn
// tick on the host seat, and orders by the tick it was fired on.
// See: context/lib/networking.md §Presentation events vs. replicated state

use super::*;
use WeaponClipAction as Action;

const FIRE: &str = "switch-origin/fire";

/// The first frame that begins `sound`.
#[track_caller]
fn frame_of<'a>(log: &'a Log, sound: &str) -> &'a Drawn {
    let mut frames = log.frames().iter();
    let heard = frames.find(|frame| frame.sounds.iter().any(|begun| begun == sound));
    heard.unwrap_or_else(|| panic!("`{sound}` never sounded"))
}

fn first_showing(log: &Log, action: Action) -> Option<&Drawn> {
    let mut frames = log.frames().iter();
    frames.find(|frame| frame.action() == Some(action))
}

#[test]
fn fire_clip_starts_with_the_cue() {
    for case in ["due", "early", "late"] {
        let mut watched = Watched::new(Cast::new(timed(300, 250)), LinkConfig::perfect());
        let index = watched.watch_and_settle(LinkConfig::perfect());
        watched.watchers[index].cues_at_once = case == "early";
        watched.idle(4);
        watched.clear_logs();
        watched.watchers[index].deaf = case == "late";
        let pressed = watched.press(firing(), 12);
        watched.watchers[index].deaf = false;
        watched.idle(120);

        let shot = f64::from(watched.applied(pressed));
        let log = &watched.watchers[index].log;
        assert_eq!(log.count(FIRE), 1, "{case}");
        let sounded = frame_of(log, FIRE);
        match case {
            "due" => assert_eq!(sounded.tick, shot),
            "early" => assert!(sounded.tick < shot - 2.0, "{} for {shot}", sounded.tick),
            _ => assert!(sounded.tick > shot + 2.0, "{} for {shot}", sounded.tick),
        }
        assert_eq!(sounded.clip(), Some((Action::Fire, 0.0)), "{case}");
        let first = first_showing(log, Action::Fire).unwrap();
        assert_eq!(
            first.tick, sounded.tick,
            "{case}: with the sound, not before"
        );
        let changes: Vec<_> = log.changes().iter().map(|change| change.2).collect();
        let expected = [Action::Idle, Action::Fire, Action::Idle].map(Some);
        assert_eq!(changes, expected, "{case}");
    }
}

#[test]
fn a_late_joiner_sees_no_shot_from_before_it() {
    let mut watched = Watched::new(Cast::new(timed(300, 250)), LinkConfig::perfect());
    watched.idle(10);
    watched.press(firing(), 3);
    let index = watched.watch_and_settle(LinkConfig::perfect());
    watched.idle(60);
    let log = &watched.watchers[index].log;
    assert_eq!(log.changes().len(), 1);
    assert_eq!(log.last().action(), Some(Action::Idle));
    assert_eq!(log.sounds(), []);
}

/// The record clears no sooner than the shot that ended its action, and on an observer
/// often later. The shell shows no more, and one begun afterwards does.
#[test]
fn a_later_cue_ends_the_record_for_good() {
    for odd in [0, 1] {
        for early in [false, true] {
            let mut watched = Watched::new(Cast::new(timed(300, 250)), LinkConfig::perfect());
            let index = watched.watch_and_settle(LinkConfig::perfect());
            watched.watchers[index].cues_at_once = early;
            watched.short(0, ReloadStyle::PerShell, 500);
            watched.clear_logs();
            watched.press(reloading(true), 45 + odd);
            let pressed = watched.press(firing(), 60);
            let again = watched.press(reloading(true), 60);

            let shot = f64::from(watched.applied(pressed));
            for (peer, log) in watched.peers() {
                let cut = match (peer.as_str(), early) {
                    ("host seat", _) | (_, false) => shot,
                    _ => frame_of(log, FIRE).tick,
                };
                assert_eq!(log.at(cut - 1.0).action(), Some(Action::Reload), "{peer}");
                assert_eq!(log.at(cut).clip(), Some((Action::Fire, 0.0)), "{peer}");
                let restarted = f64::from(watched.applied(again));
                for frame in log.frames().iter().filter(|frame| frame.tick >= cut) {
                    assert_eq!(
                        frame.action() == Some(Action::Reload),
                        frame.tick >= restarted,
                        "{peer} at {}, shot on {shot}, {restarted} next",
                        frame.tick
                    );
                }
            }
        }
    }
}

#[test]
fn the_host_seat_plays_fire_on_the_presented_tick() {
    let mut watched = Watched::new(Cast::new(timed(300, 250)), LinkConfig::perfect());
    watched.idle(10);
    watched.clear_logs();
    // The shot cuts a shell, so it orders against the record too.
    watched.short(0, ReloadStyle::PerShell, 500);
    watched.press(reloading(true), 40);
    let pressed = watched.press(firing(), 60);

    let shot = f64::from(watched.applied(pressed));
    let log = &watched.host.log;
    let sounded = frame_of(log, FIRE);
    assert!(sounded.tick < shot, "the sound waits for nothing");
    assert_eq!(sounded.action(), Some(Action::Reload));
    assert_eq!(first_showing(log, Action::Fire).unwrap().tick, shot);
    assert_eq!(log.at(shot).clip(), Some((Action::Fire, 0.0)));
}

#[test]
fn a_cue_for_another_weapon_sounds_but_plays_no_clip() {
    // The incoming weapon fires at once and hits the watcher, who still draws the
    // outgoing one's put-away.
    let mut watched = Watched::new(Cast::new(timed(200, 0)), LinkConfig::perfect());
    let index = watched.watch_and_settle(LinkConfig::perfect());
    watched.watchers[index].clock = Clock::Behind(14.0);
    watched.watchers[index].cues_at_once = true;
    watched.idle(20);
    watched.clear_logs();
    watched.press(selecting(1), 14);
    let pressed = watched.press(firing(), 60);
    let log = &watched.watchers[index].log;
    let sounded = frame_of(log, "switch-target/fire");
    assert!(sounded.tick < f64::from(watched.applied(pressed)));
    assert_eq!(
        (sounded.weapon, sounded.action()),
        (ORIGIN, Some(Action::PutAway))
    );
    let shown: Vec<_> = log.changes().iter().map(|&(_, w, a)| (w, a)).collect();
    let expected = [
        (ORIGIN, Some(Action::Idle)),
        (ORIGIN, Some(Action::PutAway)),
        (TARGET, Some(Action::Idle)),
    ];
    assert_eq!(shown, expected, "the put-away plays on, and nothing fires");

    // The outgoing weapon's cue is lost until the next one shows.
    let mut watched = Watched::new(Cast::new(timed(0, 0)), LinkConfig::perfect());
    let index = watched.watch_and_settle(LinkConfig::perfect());
    watched.idle(20);
    watched.clear_logs();
    watched.watchers[index].cueless = true;
    watched.press(firing(), 6);
    watched.press(selecting(1), 40);
    assert_eq!(watched.watchers[index].log.last().weapon, TARGET);
    watched.watchers[index].cueless = false;
    watched.idle(60);
    let log = &watched.watchers[index].log;
    let sounded = frame_of(log, FIRE);
    assert_eq!(
        (sounded.weapon, sounded.action()),
        (TARGET, Some(Action::Idle))
    );
    assert!(first_showing(log, Action::Fire).is_none(), "nor after it");
}
