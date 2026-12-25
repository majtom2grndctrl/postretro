// Weapon changes on every other peer: the model in the hand, the clips it plays and
// the put-away and draw around it all wait for the tick they belong to.
// See: context/lib/networking.md §Host-side remote-pawn presentation

use super::*;
use WeaponClipAction as Action;

type Hands = Vec<(f64, Option<String>)>;

/// The weapon changes the host made, and those `log` drew.
fn hands(watched: &Watched, log: &Log) -> (Hands, Hands) {
    let mut held: Hands = Vec::new();
    let truth = watched.truth.iter();
    for (tick, weapon) in truth.map(|truth| (f64::from(truth.stamp), truth.weapon.clone())) {
        if held.last().is_none_or(|(_, last)| *last != weapon) {
            held.push((tick, weapon));
        }
    }
    let mut drawn: Hands = Vec::new();
    for frame in log.frames() {
        let weapon = frame.weapon.map(str::to_owned);
        if drawn.last().is_none_or(|(_, last)| *last != weapon) {
            drawn.push((frame.tick, weapon));
        }
    }
    (held, drawn)
}

/// Every peer changed weapon where the host did and in its order: the host seat on the
/// very tick, a watcher on it or on the snapshot after. Clips change with the model.
#[track_caller]
fn assert_changes_on_their_ticks(watched: &Watched, changes: usize) {
    for (peer, log) in watched.peers() {
        let (held, drawn) = hands(watched, log);
        let names = |hands: &Hands| -> Vec<_> { hands.iter().map(|hand| hand.1.clone()).collect() };
        assert_eq!(names(&drawn), names(&held), "{peer}");
        assert_eq!(held.len() - 1, changes, "{held:?}");
        for ((tick, _), (drew, _)) in held.iter().zip(&drawn).skip(1) {
            let late = drew - tick;
            let allowed = if peer == "host seat" { 0.0 } else { 1.0 };
            assert!((0.0..=allowed).contains(&late), "{peer}: {drew} for {tick}");
        }
        for pair in log.frames().windows(2) {
            if pair[0].weapon != pair[1].weapon {
                let action = pair[1].action();
                assert_ne!(action, Some(Action::PutAway), "{peer}: of the last weapon");
                assert_eq!(action.is_some(), pair[1].weapon.is_some(), "{peer}");
            }
        }
    }
}

fn watched_switching(lower_ms: u32, raise_ms: u32) -> Watched {
    let mut watched = Watched::new(Cast::new(timed(lower_ms, raise_ms)), LinkConfig::perfect());
    let index = watched.watch_and_settle(delayed(75));
    // Far enough that every change arrives well ahead of its tick.
    watched.watchers[index].clock = Clock::Behind(20.0);
    watched.idle(20);
    watched.clear_logs();
    watched
}

#[test]
fn a_remote_switch_shows_put_away_then_draw() {
    let mut watched = watched_switching(600, 400);
    let pressed = watched.press(selecting(1), 12);
    // Mid-lower the choice changes, and the put-away runs on.
    watched.press(selecting(2), 60);
    watched.idle(60);
    let lowered = f64::from(watched.applied(pressed));
    let actions = watched.actions_since(0);
    let [(lower, repointed), (raise, raised)] = actions[..] else {
        panic!("one put-away and one draw: {actions:?}")
    };
    assert_eq!((lower.duration_ms, raise.duration_ms), (600, 400));
    for (peer, log) in watched.peers() {
        let changes = log.changes();
        let expected = [
            (changes[0].0, ORIGIN, Some(Action::Idle)),
            (lowered, ORIGIN, Some(Action::PutAway)),
            (f64::from(repointed), THIRD, Some(Action::Draw)),
            (changes[3].0, THIRD, Some(Action::Idle)),
        ];
        assert_eq!(changes, expected, "{peer}");
        assert!(
            (0.0..=1.0).contains(&(changes[3].0 - f64::from(raised))),
            "{peer}"
        );
    }

    // A resync puts nothing away and draws nothing.
    watched.clear_logs();
    resync(&mut watched.fixture, 0, watched.next);
    watched.idle(60);
    for (peer, log) in watched.peers() {
        let changes: Vec<_> = log.changes().iter().map(|&(_, w, a)| (w, a)).collect();
        let idle = Some(Action::Idle);
        assert_eq!(changes, [(THIRD, idle), (ORIGIN, idle)], "{peer}");
    }
}

/// The host hears nothing from the shooter as the lower ends, so its repoint waits.
#[test]
fn a_put_away_holds_its_last_frame_until_the_repoint() {
    let mut watched = watched_switching(200, 200);
    watched.press(selecting(1), 4);
    watched.fixture.cut_up = true;
    watched.idle(40);
    watched.fixture.cut_up = false;
    watched.idle(80);
    let (lower, repointed) = watched.actions_since(0)[0];
    let ran_out = f64::from(lower.start_tick) + 12.0;
    assert!(
        f64::from(repointed) > ran_out + 4.0,
        "{lower:?} to {repointed}"
    );
    for (peer, log) in watched.peers() {
        let held = log.frames().iter();
        let held = held.filter(|frame| frame.tick >= ran_out && frame.tick < repointed.into());
        for frame in held {
            assert_eq!(frame.weapon, ORIGIN, "{peer} at {}", frame.tick);
            assert_eq!(frame.clip(), Some((Action::PutAway, 1.0)), "{peer}");
        }
        // The raise ran out meanwhile, so no record names the tick to a watcher.
        assert_eq!(log.at(repointed + 1).weapon, TARGET, "{peer}");
        assert_eq!(log.count("switch-origin/putAway_end"), 1, "{peer}");
    }
}

#[test]
fn mount_entries_and_draw_change_on_one_frame() {
    let mut watched = watched_switching(300, 300);
    let index = 0;
    watched.press(selecting(1), 26);
    // The news is in, and the drawn tick is still inside the lower.
    let watcher = &watched.watchers[index];
    let news = watcher
        .peer
        .replication
        .observed_active_weapon_archetype(wire::NetworkId(watched.fixture.pawn_network()));
    assert_eq!(news, TARGET);
    let drawn = watcher.log.last();
    assert_eq!(
        (drawn.weapon, drawn.action()),
        (ORIGIN, Some(Action::PutAway))
    );

    watched.idle(60);
    let repointed = watched.actions_since(0)[1].0.start_tick;
    for (peer, log) in watched.peers() {
        let before = log.at(repointed - 1);
        assert_eq!(
            (before.weapon, before.action()),
            (ORIGIN, Some(Action::PutAway))
        );
        let after = log.at(repointed);
        assert_eq!(after.weapon, TARGET, "{peer}");
        assert_eq!(after.clip(), Some((Action::Draw, 0.0)), "{peer}");
        assert!(
            after
                .sounds
                .contains(&"switch-target/draw_start".to_owned())
        );
    }
    assert_changes_on_their_ticks(&watched, 1);
}

/// The tick it was fired on says whose shot it is, not the weapon the news names by then.
#[test]
fn a_shot_before_the_lower_plays_the_outgoing_weapons_fire() {
    for link in [delayed(75), lossy()] {
        // Without a lower the next weapon is in the hand a tick or so after the shot,
        // which is before even the host seat draws it.
        for lower_ms in [100, 0] {
            let label = format!("lower {lower_ms} on {link:?}");
            let cast = Cast::new(timed(lower_ms, 300));
            let mut watched = Watched::new(cast, LinkConfig::perfect());
            let index = watched.watch_and_settle(link);
            // Far enough that a lost cue comes again ahead of its tick.
            watched.watchers[index].clock = Clock::Behind(40.0);
            watched.idle(60);
            watched.clear_logs();
            let pressed = watched.press(firing(), 1);
            watched.press(selecting(1), 30);
            let shot = watched.applied(pressed);
            let watcher = &watched.watchers[index];
            let pawn = wire::NetworkId(watched.fixture.pawn_network());
            let replication = &watcher.peer.replication;
            let news = replication.observed_active_weapon_archetype(pawn);
            assert_eq!(news, TARGET, "{label}: the news is in");
            assert!(watcher.log.last().tick < shot.into(), "{label}");
            let mut held = watched.truth.iter();
            let taken = held.find(|truth| truth.weapon.as_deref() == TARGET);
            let taken = taken.unwrap().stamp;
            assert!(taken > shot, "{label}");
            assert!(lower_ms > 0 || taken <= shot + 2, "{label}: {taken}");

            watched.idle(80);
            for (peer, log) in watched.peers() {
                let fired = log.at(shot);
                assert_eq!(fired.weapon, ORIGIN, "{peer}, {label}");
                assert_eq!(fired.clip(), Some((Action::Fire, 0.0)), "{peer}, {label}");
                assert_eq!(log.count("switch-origin/fire"), 1, "{peer}, {label}");
                assert_eq!(log.heard("switch-target/fire"), [""; 0], "{peer}, {label}");
                let next = log.frames().iter();
                let mut next = next.filter(|frame| frame.weapon == TARGET).peekable();
                assert!(next.peek().is_some(), "{peer}, {label}");
                assert!(
                    next.all(|frame| frame.action() != Some(Action::Fire)),
                    "{peer}, {label}"
                );
            }
        }
    }
}

#[test]
fn every_weapon_change_waits_for_its_tick_in_order() {
    // A raise of nothing.
    let mut watched = watched_switching(200, 0);
    watched.press(selecting(1), 60);
    assert_changes_on_their_ticks(&watched, 1);

    // A resync, then another inside one interpolation delay.
    let mut watched = watched_switching(200, 200);
    resync(&mut watched.fixture, 1, watched.next);
    watched.idle(6);
    resync(&mut watched.fixture, 2, watched.next);
    watched.idle(60);
    assert_changes_on_their_ticks(&watched, 2);

    // A drop mid-reload, and the weapon taken up again.
    let mut watched = watched_switching(200, 200);
    let weapon = watched.fixture.host_weapon(0);
    watched.short(0, ReloadStyle::Magazine, 1000);
    watched.press(reloading(true), 20);
    watched.press(dropping(), 60);
    assert!(sim::acquire_wieldable_at_for_test(
        &mut watched.fixture.host.borrow_mut(),
        watched.fixture.host_actors.pawn,
        0,
        weapon,
    ));
    watched.idle(60);
    let changes = hands(&watched, &watched.host.log).0.len() - 1;
    assert!(changes > 0);
    assert_changes_on_their_ticks(&watched, changes);
}

#[test]
fn a_client_that_joins_mid_lower_draws_the_outgoing_weapon() {
    let mut watched = Watched::new(Cast::new(timed(2000, 300)), LinkConfig::perfect());
    watched.idle(10);
    watched.press(selecting(1), 30);
    let index = watched.watch(LinkConfig::perfect());
    watched.idle(200);
    let (_, repointed) = watched.actions_since(0)[0];
    let log = &watched.watchers[index].log;
    let first = &log.frames()[0];
    assert!(first.tick < f64::from(repointed), "it joins mid-lower");
    assert_eq!(
        (first.weapon, first.action()),
        (ORIGIN, Some(Action::PutAway))
    );
    assert_eq!(log.at(repointed - 1).weapon, ORIGIN);
    assert_eq!(log.at(repointed).weapon, TARGET);
}

#[test]
fn a_switch_back_to_a_reload_left_running_draws_first() {
    let mut watched = watched_switching(200, 200);
    watched.short(0, ReloadStyle::Magazine, 3000);
    watched.press(reloading(true), 80);
    resync(&mut watched.fixture, 1, watched.next);
    // Until every peer draws it.
    watched.idle(30);
    watched.clear_logs();
    watched.press(selecting(0), 200);
    let actions = watched.actions_since(0);
    let (reload, _) = actions[2];
    assert_eq!(reload.kind, wire::WireWeaponActionKind::Reload);
    for (peer, log) in watched.peers() {
        let shown: Vec<_> = log.changes().iter().map(|&(_, w, a)| (w, a)).collect();
        let expected = [
            (TARGET, Some(Action::Idle)),
            (TARGET, Some(Action::PutAway)),
            (ORIGIN, Some(Action::Draw)),
            (ORIGIN, Some(Action::Reload)),
            (ORIGIN, Some(Action::Idle)),
        ];
        assert_eq!(shown, expected, "{peer}");
        let resumed = &log.changes()[3];
        let (_, time) = log.at(resumed.0).clip().unwrap();
        let phase = (resumed.0 - f64::from(reload.start_tick)) / 180.0;
        assert!(
            (f64::from(time) - phase).abs() < 1e-3,
            "{peer}: {time}, not {phase}"
        );
        assert!(time > 0.3, "{peer}: past its early mark");
        let heard = log.heard("switch-origin/reload");
        let ahead = ["switch-origin/reload_late", "switch-origin/reload_end"];
        assert_eq!(heard, ahead, "{peer}");
    }
}
