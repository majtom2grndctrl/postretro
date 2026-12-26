// News that finds an action already under way: on a peer that sees the pawn for the
// first time, and on one that has been showing it.
// See: context/lib/networking.md §Presentation events vs. replicated state

use super::*;
use WeaponClipAction as Action;

/// Every snapshot carries a pawn that moves.
fn walking() -> sim::SimCommand {
    let mut command = neutral();
    command.movement.wish_dir = Vec2::X;
    command
}

const MARKS: [&str; 4] = ["start", "early", "late", "end"];

fn mark(name: &str) -> String {
    format!("switch-origin/reload_{name}")
}

fn marks_heard(log: &Log) -> [usize; 4] {
    MARKS.map(|name| log.count(&mark(name)))
}

/// A three-second reload, `into` ticks along when the watcher asks to join.
fn joined_mid_reload(into: u32, clock: Clock) -> (Watched, u32) {
    let mut watched = Watched::new(Cast::new(timed(300, 250)), LinkConfig::perfect());
    watched.idle(10);
    watched.short(0, ReloadStyle::Magazine, 3000);
    let pressed = watched.press(reloading(true), into);
    let started = watched.applied(pressed);
    watched.watch(delayed(75));
    watched.watchers[0].clock = clock;
    while watched.watchers[0].log.frames().is_empty() {
        watched.step(walking());
        assert!(
            watched.now() < started + 100,
            "it joins before the reload ends"
        );
    }
    (watched, started)
}

#[track_caller]
fn assert_reloads_at_phase(frame: &Drawn, started: u32) {
    let (action, time) = frame.clip().expect("an action shows");
    assert_eq!(action, Action::Reload, "tick {}", frame.tick);
    let expected = (frame.tick - f64::from(started)) / 180.0;
    assert!(
        (f64::from(time) - expected).abs() < 1e-3,
        "{time} at tick {}, not {expected}",
        frame.tick
    );
}

#[test]
fn a_late_joiner_starts_at_the_current_phase() {
    let (mut watched, started) = joined_mid_reload(10, Clock::Behind(BEHIND));
    watched.idle(200);
    let log = &watched.watchers[0].log;
    let first = &log.frames()[0];
    assert_reloads_at_phase(first, started);
    assert_eq!(first.layer.blend().unwrap().weight(), 1.0, "with no fade");
    let expected = MARKS.map(|name| {
        let at = match name {
            "start" => 0.0,
            "early" => 0.3,
            "late" => 0.9,
            _ => 1.0,
        };
        usize::from((first.tick - f64::from(started)) / 180.0 < at)
    });
    assert_eq!(expected[0], 0, "it joined under way");
    assert_eq!(marks_heard(log), expected);
}

/// Before time sync names a tick the pawn is drawn at the newest news of it. The clock
/// then names an earlier one, before a mark that has sounded or before the start.
#[test]
fn a_clock_that_starts_behind_the_news_repeats_nothing() {
    // The early mark is 54 ticks along; whatever the join took, some of these pass it.
    for back in [12.0, 90.0] {
        let (mut watched, started) = joined_mid_reload(4, Clock::Unnamed);
        while f64::from(watched.now()) < f64::from(started) + 66.0 {
            watched.step(walking());
        }
        let held = watched.watchers[0].log.last().clone();
        assert!(held.tick > f64::from(started) + 54.0, "{}", held.tick);
        for frame in watched.watchers[0].log.frames() {
            assert_reloads_at_phase(frame, started);
        }
        assert_eq!(marks_heard(&watched.watchers[0].log), [0, 1, 0, 0]);

        watched.watchers[0].clock = Clock::Behind(back);
        watched.idle(1);
        let stepped = watched.watchers[0].log.last().clone();
        assert!(stepped.tick < held.tick);
        if stepped.tick < f64::from(started) {
            assert_eq!(stepped.action(), Some(Action::Idle), "it has yet to begin");
        } else {
            assert_reloads_at_phase(&stepped, started);
        }
        watched.idle(300);
        let log = &watched.watchers[0].log;
        assert_eq!(marks_heard(log), [0, 1, 1, 1], "{back} behind");
        let begins = log.changes();
        let begins = begins
            .iter()
            .filter(|(.., action)| *action == Some(Action::Reload));
        let expected = if stepped.tick < f64::from(started) {
            2
        } else {
            1
        };
        assert_eq!(
            begins.count(),
            expected,
            "it starts again only by being unstarted"
        );
        assert_reloads_at_phase(log.at(started + 100), started);
    }
}

/// The start of a new action reaches a peer on the tick's own snapshot, a tick later,
/// or after a lost one.
#[test]
fn a_first_event_fires_once_on_arrival_but_not_for_a_joiner() {
    for odd in [false, true] {
        for lost in [false, true] {
            let mut watched = Watched::new(Cast::new(timed(300, 250)), LinkConfig::perfect());
            let showing = watched.watch_and_settle(LinkConfig::perfect());
            // Ahead of the news, so each start arrives when its tick has been drawn.
            watched.watchers[showing].clock = Clock::Behind(0.0);
            watched.idle(8 + u32::from((watched.now() % 2 == 1) != odd));
            watched.short(0, ReloadStyle::Magazine, 3000);
            watched.clear_logs();
            watched.watchers[showing].deaf = lost;
            let joining = watched.watch(LinkConfig::perfect());
            let pressed = watched.press(reloading(true), 6);
            watched.watchers[showing].deaf = false;
            watched.idle(250);
            let started = watched.applied(pressed);

            let log = &watched.watchers[showing].log;
            assert_eq!(marks_heard(log), [1; 4], "odd {odd}, lost {lost}");
            let (heard, _) = log.sounds()[0];
            assert!(heard >= f64::from(started));
            assert_eq!(heard > f64::from(started) + 2.0, lost, "heard at {heard}");
            assert_reloads_at_phase(log.at(started + 60), started);

            let joiner = &watched.watchers[joining].log;
            assert_eq!(marks_heard(joiner), [0, 1, 1, 1], "odd {odd}, lost {lost}");
        }
    }
}
