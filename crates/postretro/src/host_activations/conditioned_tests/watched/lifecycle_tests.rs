// A running action when its weapon, its pawn or its level goes, and when its pawn
// goes down and comes back.
// See: context/lib/networking.md §Host-side remote-pawn presentation

use super::life_states::{downs_at_zero_health, respawn};
use super::owner_tests::{assert_on_the_clock, view_marks};
use super::*;
use WeaponClipAction as Action;

/// A watched pawn 30 ticks into a two-second reload, past its start mark alone.
fn mid_reload() -> Watched {
    let cast = Cast::new(timed(200, 200));
    reload_under_way(Watched::new(cast, LinkConfig::perfect()))
}

fn reload_under_way(mut watched: Watched) -> Watched {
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
    assert_the_reload_ran_whole(watched, started);
}

/// Every other peer showed the two-second reload begun on `started` at its phase
/// throughout, and paid what was ahead of its first 30 ticks once.
#[track_caller]
fn assert_the_reload_ran_whole(watched: &Watched, started: f64) {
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

/// A mod's event brings the pawn down on the tick its health runs out, and the host puts
/// it back where players respawn, all while its reload runs.
#[test]
fn a_reload_outlasts_the_downed_state_and_the_respawn() {
    let cast = Cast::new(timed(200, 200));
    let (watched, ctx) = Watched::scripted(cast, LinkConfig::perfect());
    let mut events = downs_at_zero_health(&ctx);
    let mut watched = reload_under_way(watched);
    let record = watched.record().unwrap();
    let pawn = watched.fixture.host_actors.pawn;
    let live = |watched: &Watched| {
        let registry = watched.fixture.host.borrow();
        let state = registry
            .get_component::<PlayerMovementComponent>(pawn)
            .unwrap()
            .life_state;
        let health = registry.get_component::<HealthComponent>(pawn).unwrap();
        let at = registry.get_component::<Transform>(pawn).unwrap().position;
        (state, health.current, health.death_handled, at)
    };
    let named = |state: &str| {
        let content = ctx.data_registry.borrow();
        let mut players = content.entities.iter();
        let states = players.find_map(|entity| entity.life_states.as_ref());
        states.unwrap().state(state).unwrap().0
    };

    let (alive, _, _, stood) = live(&watched);
    assert_eq!(alive, named("alive"));
    let mut hurt = ctx.registry.borrow_mut();
    let Ok(ComponentValue::Health(health)) =
        hurt.get_component_value_mut(pawn, ComponentKind::Health)
    else {
        panic!("the player has health")
    };
    health.current = 0.0;
    drop(hurt);
    for _ in 0..25 {
        watched.idle(1);
        events.run_tick(&ctx, Default::default(), &mut Vec::new());
    }
    let (state, health, dead, _) = live(&watched);
    assert_eq!((state, health, dead), (named("down"), 0.0, true));

    respawn::respawns_at(&ctx, pawn, stood + Vec3::X * 10.0, 0.0);
    respawn::request(&ctx, pawn);
    for _ in 0..105 {
        watched.idle(1);
        events.run_tick(&ctx, Default::default(), &mut Vec::new());
    }
    let (state, health, dead, at) = live(&watched);
    assert_eq!((state, dead), (named("alive"), false));
    assert!(health > 0.0);
    assert!(at.distance(stood) > 9.0, "it stands at {at}");

    assert_the_reload_ran_whole(&watched, f64::from(record.start_tick));
    let owner = &watched.owner;
    assert_on_the_clock(&record, &owner.showing(Action::Reload));
    assert_eq!(owner.actions(), [Action::Reload, Action::Idle].map(Some));
    let marks = view_marks("switch-origin", "reload");
    assert_eq!(owner.heard("/reload"), marks[1..]);
    let body: Vec<_> = owner.body.changes().iter().map(|it| it.2).collect();
    assert_eq!(body, [Action::Reload, Action::Idle].map(Some));
}
