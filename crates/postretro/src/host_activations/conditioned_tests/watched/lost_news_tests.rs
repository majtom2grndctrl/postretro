// News of an action that a client's link loses while the host will not repeat it.
// See: context/lib/networking.md §Join baseline budget

use super::*;
use WeaponClipAction as Action;

#[track_caller]
fn idle_until(watched: &mut Watched, done: impl Fn(&Watched) -> bool) {
    for _ in 0..600 {
        if done(watched) {
            return;
        }
        watched.idle(1);
    }
    panic!("it never came");
}

/// The first tick of the action watcher `index` last heard of.
fn told(watched: &Watched, index: usize) -> Option<u32> {
    let watcher = &watched.watchers[index];
    let pawn = watcher.pawn(&watched.fixture)?;
    let mut pawns = watcher.peer.replication.presented_pawn_weapons();
    let state = pawns.find(|shown| shown.pawn == pawn)?.timeline.newest()?;
    Some(state.action?.start_tick)
}

// Regression: while the ack of a client's first baseline is on its way, the host sends
// each change of the pawn once. A snapshot lost then left the client to hear of a
// reload late, take it for one long under way, and never play its first event.
#[test]
fn a_reload_lost_behind_an_unacked_baseline_starts_on_its_tick_and_pays_every_event() {
    let mut watched = Watched::new(Cast::new(timed(300, 250)), LinkConfig::perfect());
    watched.idle(10);
    watched.short(0, ReloadStyle::Magazine, 3000);
    let index = watched.watch(delayed(250));
    // Behind the news, however late it comes.
    watched.watchers[index].clock = Clock::Behind(45.0);
    idle_until(&mut watched, |watched| {
        watched.watchers[index].pawn(&watched.fixture).is_some()
    });

    watched.watchers[index].deaf = true;
    watched.press(reloading(true), 1);
    idle_until(&mut watched, |watched| watched.record().is_some());
    // Snapshots leave every second tick.
    watched.idle(1);
    watched.watchers[index].deaf = false;
    let started = watched.record().unwrap().start_tick;

    let accepted = |watched: &Watched| {
        let replication = &watched.watchers[index].peer.replication;
        replication.latest_server_tick().unwrap()
    };
    idle_until(&mut watched, |watched| accepted(watched) >= started);
    assert_eq!(told(&watched, index), None, "that snapshot says nothing");
    idle_until(&mut watched, |watched| told(watched, index).is_some());
    assert_eq!(told(&watched, index), Some(started));

    watched.idle(250);
    let log = &watched.watchers[index].log;
    assert_eq!(log.at(started - 1).action(), Some(Action::Idle));
    assert_eq!(log.at(started).clip(), Some((Action::Reload, 0.0)));
    for mark in ["start", "early", "late", "end"] {
        assert_eq!(log.count(&format!("switch-origin/reload_{mark}")), 1);
    }
}
