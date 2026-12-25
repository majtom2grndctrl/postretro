// A running action when its weapon, its pawn or its level goes, and when its pawn
// goes down and comes back.

use super::*;
use WeaponClipAction as Action;

/// A watched pawn 30 ticks into a two-second reload, past its start mark alone.
fn mid_reload() -> Watched {
    let mut watched = Watched::new(Cast::new(timed(200, 200)), LinkConfig::perfect());
    watched.watch_and_settle(LinkConfig::perfect());
    watched.short(0, ReloadStyle::Magazine, 2000);
    watched.press(reloading(true), 30);
    for (peer, log) in watched.peers() {
        assert_eq!(log.last().action(), Some(Action::Reload), "{peer}");
    }
    watched.clear_logs();
    watched
}

#[track_caller]
fn assert_reload_is_over(watched: &Watched, from: f64) {
    for (peer, log) in watched.peers() {
        assert_eq!(log.heard("switch-origin/reload"), [""; 0], "{peer}");
        for frame in log.frames().iter().filter(|frame| frame.tick >= from) {
            assert_ne!(
                frame.action(),
                Some(Action::Reload),
                "{peer} at {}",
                frame.tick
            );
        }
    }
    assert_eq!(watched.record(), None);
}

#[test]
fn drop_install_and_pawn_change_end_the_action() {
    a_drop_ends_it();
    an_install_with_another_pawn_ends_it();
}

fn a_drop_ends_it() {
    let mut watched = mid_reload();
    let pressed = watched.press(dropping(), 120);
    let dropped = f64::from(watched.applied(pressed));
    // A watcher knows it from the snapshot after.
    assert_reload_is_over(&watched, dropped + 1.0);
    for (peer, log) in watched.peers() {
        assert_eq!(
            log.at(dropped - 1.0).action(),
            Some(Action::Reload),
            "{peer}"
        );
        assert_ne!(log.last().weapon, ORIGIN, "{peer}");
    }
}

fn an_install_with_another_pawn_ends_it() {
    let mut watched = mid_reload();
    let old_network = watched.fixture.pawn_network();
    watched.fixture.lifecycle_drive = true;
    watched.fixture.retired_pawn_network = Some(old_network);
    watched.fixture.server.set_level_parity(None);
    let Watched { fixture, host, .. } = &mut watched;
    fixture.reset_host_level_through_endpoint(&mut host.weapons);
    watched.host.actions.clear_level();
    for watcher in &mut watched.watchers {
        watcher.unload_level(&watched.fixture);
    }
    watched.idle(20);
    for (peer, log) in watched.peers() {
        assert_eq!(log.frames().len(), 0, "{peer} draws no pawn between levels");
    }

    let parity = Some(("test-level".into(), [0x5a; 32]));
    watched.fixture.server.set_level_parity(parity);
    let Fixture { server, client, .. } = &mut watched.fixture;
    postretro_net::harness::reveal_both(server, client, "test-level");
    for watcher in &mut watched.watchers {
        let client = &mut watcher.peer.client;
        postretro_net::harness::reveal_both(&mut watched.fixture.server, client, "test-level");
    }
    watched.idle(200);
    assert_ne!(watched.fixture.pawn_network(), old_network, "another pawn");
    assert_reload_is_over(&watched, 0.0);
    for (peer, log) in watched.peers() {
        let changes: Vec<_> = log.changes().iter().map(|&(_, w, a)| (w, a)).collect();
        assert_eq!(changes, [(ORIGIN, Some(Action::Idle))], "{peer}");
        assert_eq!(log.sounds(), [], "{peer}");
    }
}

#[test]
fn a_departed_clients_pawn_leaves_nothing_behind() {
    let mut watched = mid_reload();
    let closed = watched
        .fixture
        .server
        .close_relay_connection(CLIENT, postretro_net::slots::CloseCause::Disconnect)
        .unwrap();
    watched.fixture.retired_pawn_network = Some(watched.fixture.pawn_network());
    watched
        .fixture
        .drive_switch_lifecycle(std::slice::from_ref(&closed));
    for _ in 0..60 {
        let in_tick = watched.fixture.tick;
        watched.fixture.host_tick();
        watched.host.observe_tick(&mut watched.fixture, in_tick);
        watched.host.draw(&mut watched.fixture);
        let now = watched.now();
        for watcher in &mut watched.watchers {
            watcher.receive(&mut watched.fixture);
            watcher.draw(&watched.fixture, now);
        }
    }
    let watcher = &watched.watchers[0];
    assert_eq!(watcher.peer.replication.presented_pawn_weapons().count(), 0);
    assert_eq!(watched.host.log.frames().len(), 0);
    for (peer, log) in watched.peers() {
        assert_eq!(log.sounds(), [], "{peer}");
    }
}

/// Death ends nothing: the weapon's state runs on, and the clip with it.
#[test]
fn a_downed_pawn_returns_to_the_current_phase() {
    let mut watched = mid_reload();
    a_reload_outlasts_death(&mut watched);

    // Nor does it end a switch.
    let mut watched = Watched::new(Cast::new(timed(500, 500)), LinkConfig::perfect());
    watched.watch_and_settle(LinkConfig::perfect());
    watched.clear_logs();
    watched.press(selecting(1), 12);
    set_health(&watched, 0.0);
    watched.idle(10);
    set_health(&watched, 100.0);
    watched.idle(80);
    let actions = watched.actions_since(0);
    let [(lower, repointed), (raise, _)] = actions[..] else {
        panic!("one put-away and one draw: {actions:?}")
    };
    for (peer, log) in watched.peers() {
        for frame in log.frames() {
            let begun = [(lower, Action::PutAway), (raise, Action::Draw)];
            for (index, (record, shows)) in begun.into_iter().enumerate() {
                let start = f64::from(record.start_tick);
                let end = [f64::from(repointed), start + 29.0][index];
                if frame.tick < start || frame.tick >= end {
                    continue;
                }
                let (action, time) = frame.clip().unwrap();
                assert_eq!(action, shows, "{peer} at {}", frame.tick);
                let phase = ((frame.tick - start) / 30.0).min(1.0);
                assert!((f64::from(time) - phase).abs() < 1e-3, "{peer}: {time}");
            }
        }
        for mark in ["start", "early", "late", "end"] {
            assert_eq!(
                log.count(&format!("switch-origin/putAway_{mark}")),
                1,
                "{peer}"
            );
            assert_eq!(
                log.count(&format!("switch-target/draw_{mark}")),
                1,
                "{peer}"
            );
        }
    }
}

/// The shooter's pawn, on the host and on its own machine.
pub(super) fn set_health(watched: &Watched, current: f32) {
    let Fixture {
        host,
        local,
        host_actors,
        local_actors,
        ..
    } = &watched.fixture;
    for (registry, pawn) in [(host, host_actors.pawn), (local, local_actors.pawn)] {
        let mut health = health(None);
        health.current = current;
        registry.borrow_mut().set_component(pawn, health).unwrap();
    }
}

fn a_reload_outlasts_death(watched: &mut Watched) {
    let started = f64::from(watched.record().unwrap().start_tick);
    set_health(watched, 0.0);
    watched.idle(40);
    set_health(watched, 100.0);
    watched.idle(90);
    for (peer, log) in watched.peers() {
        let reloading = log.frames().iter();
        let reloading = reloading.filter(|frame| frame.tick < started + 119.0);
        for frame in reloading {
            let (action, time) = frame.clip().unwrap();
            assert_eq!(action, Action::Reload, "{peer} at {}", frame.tick);
            let phase = (frame.tick - started) / 120.0;
            assert!(
                (f64::from(time) - phase).abs() < 1e-3,
                "{peer}: {time}, not {phase}"
            );
        }
        let ahead = ["early", "late", "end"].map(|mark| format!("switch-origin/reload_{mark}"));
        assert_eq!(log.heard("switch-origin/reload"), ahead, "{peer}");
        assert_eq!(log.last().action(), Some(Action::Idle), "{peer}");
    }
}
