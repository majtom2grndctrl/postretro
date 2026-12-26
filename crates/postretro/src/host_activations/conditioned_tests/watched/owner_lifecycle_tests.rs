// The owning client's view and body when an action's last tick falls between frames,
// and when its weapon, its pawn, its level or its connection goes.
// See: context/lib/networking.md §Combat authority

use super::owner_tests::{phase, view_marks};
use super::*;
use WeaponClipAction as Action;

const LINKS: [fn() -> LinkConfig; 3] = [LinkConfig::perfect, || delayed(75), lossy];

fn short(link: LinkConfig, style: ReloadStyle, ms: u32) -> Watched {
    let mut watched = Watched::new(Cast::new(timed(300, 250)), link);
    watched.idle(120);
    watched.short(0, style, ms);
    watched.owner.clear();
    watched
}

/// The owner 60 ticks into a two-second reload, in its view and on its body.
fn mid_reload(link: LinkConfig) -> Watched {
    let mut watched = short(link, ReloadStyle::Magazine, 2000);
    watched.press(reloading(true), 60);
    assert_eq!(watched.owner.last().action(), Some(Action::Reload));
    assert_eq!(watched.owner.body.last().action(), Some(Action::Reload));
    watched.owner.clear();
    watched
}

/// No mark of the reload sounds, and nothing draws one from command tick `from` on.
#[track_caller]
fn assert_reload_is_over(watched: &Watched, from: f64) {
    let owner = &watched.owner;
    assert_eq!(owner.heard("/reload"), [""; 0]);
    for seen in owner.seen.iter().filter(|seen| seen.at >= from) {
        assert_ne!(seen.action(), Some(Action::Reload), "view at {}", seen.at);
        let body = seen.body_action();
        assert_ne!(body, Some(Action::Reload), "body at {}", seen.at);
        assert!(!seen.frame.meter.1, "meter at {}", seen.at);
    }
}

#[test]
fn the_owner_hears_every_mark_a_finished_action_owes() {
    let shell = view_marks("switch-origin", "reload");
    for link in LINKS.map(|link| link()) {
        for fps in [144.0, 60.0, 30.0, 8.0] {
            // A whole number of ticks, one that is not, and shells that carry a
            // fraction from each into the next.
            for (style, ms, cycles) in [
                (ReloadStyle::Magazine, 500, 1),
                (ReloadStyle::Magazine, 510, 1),
                (ReloadStyle::PerShell, 320, 3),
            ] {
                let mut watched = short(link, style, ms);
                watched.owner.fps = fps;
                watched.press(reloading(true), 140);
                let marks = vec![shell.clone(); cycles].concat();
                let heard = watched.owner.heard("/reload");
                assert_eq!(heard, marks, "{style:?} of {ms} at {fps} fps, {link:?}");
            }
        }
    }
}

/// The carry makes every sixth shell a tick longer than the others.
#[test]
fn shells_of_uneven_ticks_each_play_once_on_the_owner() {
    for link in LINKS.map(|link| link()) {
        let mut watched = Watched::new(Cast::new(timed(300, 250)), link);
        watched.idle(120);
        short_weapon(&watched.fixture, 0, ReloadStyle::PerShell, 320, 6);
        watched.owner.clear();
        let since = watched.now();
        watched.press(reloading(true), 200);
        let actions = watched.actions_since(since);
        let spans: Vec<_> = actions
            .iter()
            .map(|(record, ended)| ended - record.start_tick)
            .collect();
        assert_eq!(spans, [19, 19, 19, 19, 19, 20]);
        let marks = vec![view_marks("switch-origin", "reload"); 6].concat();
        assert_eq!(watched.owner.heard("/reload"), marks, "{link:?}");
    }
}

/// The switch is pressed on the tick this client sees the reload complete, and just
/// before it.
#[test]
fn a_switch_at_the_reloads_end_keeps_what_it_owed() {
    for link in LINKS.map(|link| link()) {
        let run = |after: Option<u32>| {
            let mut watched = short(link, ReloadStyle::Magazine, 500);
            let pressed = watched.press(reloading(true), 1);
            for _ in 0..after.unwrap_or(80) {
                watched.idle(1);
            }
            if after.is_some() {
                watched.press(selecting(1), 100);
            }
            (watched, pressed)
        };
        let (whole, pressed) = run(None);
        let last = whole.owner.showing(Action::Reload).last().unwrap().at;
        let ends = last as u32 + 1 - pressed - 1;
        for (early, marks) in [(0, 4), (12, 3)] {
            let (watched, _) = run(Some(ends - early));
            let heard = watched.owner.heard("");
            let mut expected = view_marks("switch-origin", "reload");
            expected.truncate(marks);
            if early > 0 {
                // Whatever is ahead of the cut stays unheard.
                let reload = watched.owner.heard("/reload").len();
                assert!((2..=marks).contains(&reload), "{link:?}: {heard:?}");
                expected.truncate(reload);
            }
            expected.extend(view_marks("switch-origin", "putAway"));
            expected.extend(view_marks("switch-target", "draw"));
            assert_eq!(heard, expected, "{early} early, {link:?}");
        }
    }
}

#[test]
fn a_drop_ends_the_owners_reload() {
    for link in LINKS.map(|link| link()) {
        let mut watched = mid_reload(link);
        watched.press(dropping(), 120);
        let owner = &watched.owner;
        let gone = owner
            .seen
            .iter()
            .find(|seen| seen.frame.weapon.as_deref() != ORIGIN)
            .expect("the weapon left the hand");
        assert_ne!(gone.action(), Some(Action::Reload), "{link:?}");
        assert!(!gone.fades(), "{link:?}: another weapon starts on its pose");
        let body = watched.owner.body.last();
        assert_ne!(body.weapon, ORIGIN, "{link:?}");
        let after = gone.at + 12.0;
        let late = owner.seen.iter().filter(|seen| seen.at >= after);
        for seen in late {
            assert_ne!(seen.action(), Some(Action::Reload));
        }
        assert_eq!(watched.record(), None);
        let heard = owner.heard("/reload");
        assert!(heard.len() < 3, "{link:?}: {heard:?}");
    }
}

/// The client leaves the level, or the game, with a cut still unanswered.
#[test]
fn an_install_a_demotion_and_a_rejoin_end_the_owners_action() {
    for boundary in ["level", "demotion", "disconnect"] {
        let mut watched = mid_reload(LinkConfig::perfect());
        let switches = watched.fixture.switch_receive.as_mut().unwrap();
        switches.hold_declarations = true;
        watched.press(selecting(1), 4);
        watched.owner.clear();
        let old_network = watched.fixture.pawn_network();
        let Fixture { switch_receive, .. } = &mut watched.fixture;
        switch_receive.as_mut().unwrap().hold_declarations = false;
        watched.fixture.lifecycle_drive = true;
        watched.fixture.retired_pawn_network = Some(old_network);
        if boundary != "disconnect" {
            watched.fixture.server.set_level_parity(None);
        }
        match boundary {
            "level" => {
                let Watched { fixture, host, .. } = &mut watched;
                fixture.reset_host_level_through_endpoint(&mut host.weapons);
                fixture.owner_leaves_the_level();
            }
            "disconnect" => {
                let closed = watched
                    .fixture
                    .server
                    .close_relay_connection(CLIENT, postretro_net::slots::CloseCause::Disconnect)
                    .unwrap();
                let fixture = &mut watched.fixture;
                fixture.drive_switch_lifecycle(std::slice::from_ref(&closed));
                fixture.server.set_level_parity(None);
                fixture.replace_disconnected_switch_client(9);
                fixture.owner_leaves_the_level();
                // Another session counts its own ticks.
                watched.next = 0;
                watched.owner = Owner::default();
            }
            _ => {}
        }
        watched.idle(70);
        let parity = Some(("test-level".into(), [0x5a; 32]));
        watched.fixture.server.set_level_parity(parity);
        let Fixture { server, client, .. } = &mut watched.fixture;
        postretro_net::harness::reveal_both(server, client, "test-level");
        watched.idle(200);
        assert_ne!(watched.fixture.pawn_network(), old_network, "{boundary}");
        assert_reload_is_over(&watched, f64::from(watched.next) - 190.0);
        let last = watched.owner.last();
        assert_eq!(last.action(), Some(Action::Idle), "{boundary}");
        assert_eq!(last.frame.weapon.as_deref(), ORIGIN, "{boundary}");

        // And the next one shows like any first.
        watched.fixture.host_actors.weapon = watched.fixture.host_weapon(0);
        watched.short(0, ReloadStyle::Magazine, 1000);
        watched.owner.clear();
        watched.press(reloading(true), 100);
        let marks = view_marks("switch-origin", "reload");
        assert_eq!(watched.owner.heard("/reload"), marks, "{boundary}");
    }
}

/// The host's reload runs on through its player's death, and so do view and body.
#[test]
fn a_downed_owner_returns_to_the_current_phase() {
    for link in LINKS.map(|link| link()) {
        let mut watched = mid_reload(link);
        let (record, since) = (watched.record().unwrap(), watched.now());
        lifecycle_tests::set_health(&watched, 0.0);
        watched.idle(30);
        lifecycle_tests::set_health(&watched, 100.0);
        watched.idle(80);
        let owner = &watched.owner;
        for seen in owner.showing(Action::Reload) {
            let (_, time) = seen.clip().unwrap();
            let expected = phase(&record, seen.frame.tick.unwrap());
            assert!((time - expected).abs() < 1.0e-3, "{link:?}: {time}");
        }
        let expected = [Action::Reload, Action::Idle];
        assert_eq!(owner.actions(), expected.map(Some), "{link:?}");
        let marks = view_marks("switch-origin", "reload");
        assert_eq!(owner.heard("/reload"), marks[2..], "{link:?}, from {since}");

        // Nor does it end a switch.
        watched.owner.clear();
        watched.press(selecting(1), 10);
        lifecycle_tests::set_health(&watched, 0.0);
        watched.idle(8);
        lifecycle_tests::set_health(&watched, 100.0);
        watched.idle(120);
        let owner = &watched.owner;
        let expected = [Action::Idle, Action::PutAway, Action::Draw, Action::Idle];
        let actions = owner.actions();
        assert!(actions.ends_with(&expected.map(Some)[1..]), "{actions:?}");
        let mut marks = view_marks("switch-origin", "putAway");
        marks.extend(view_marks("switch-target", "draw"));
        assert_eq!(owner.heard(""), marks, "{link:?}");
    }
}
