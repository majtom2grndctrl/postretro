// The owning client's own body, as its shadow and mirrors draw it: the host's record
// of it, on the weapon the host has in its hand, with the client's own shots.
// See: context/lib/networking.md §Combat authority

use super::owner_tests::phase;
use super::*;
use WeaponClipAction as Action;
use postretro_foundation::{HeatResource, WeaponResource};

fn settled(cast: Cast, link: LinkConfig) -> Watched {
    let mut watched = Watched::new(cast, link);
    watched.idle(120);
    watched.owner.clear();
    watched
}

fn changes(watched: &Watched) -> Vec<(Option<&'static str>, Option<Action>)> {
    let changes = watched.owner.body.changes().into_iter();
    changes
        .map(|(_, weapon, action)| (weapon, action))
        .collect()
}

#[test]
fn a_clients_own_body_follows_the_record() {
    for link in [delayed(75), lossy()] {
        it_runs_what_the_host_records(link);
        a_shot_waits_for_what_the_body_holds(link);
    }
}

fn it_runs_what_the_host_records(link: LinkConfig) {
    let mut watched = settled(Cast::new(timed(300, 300)), link);
    watched.short(0, ReloadStyle::Magazine, 1000);
    let since = watched.now();
    watched.press(reloading(true), 90);
    let pressed = watched.press(selecting(1), 90);
    assert_eq!(
        changes(&watched),
        [
            (ORIGIN, Some(Action::Idle)),
            (ORIGIN, Some(Action::Reload)),
            (ORIGIN, Some(Action::Idle)),
            (ORIGIN, Some(Action::PutAway)),
            (TARGET, Some(Action::Draw)),
            (TARGET, Some(Action::Idle)),
        ],
        "{link:?}"
    );
    let actions = watched.actions_since(since);
    let shows = [Action::Reload, Action::PutAway, Action::Draw];
    assert_eq!(actions.len(), shows.len());
    for ((record, _), shows) in actions.iter().zip(shows) {
        let frames = watched.owner.body.frames().iter();
        let mut frames = frames
            .filter(|frame| frame.action() == Some(shows))
            .peekable();
        assert!(frames.peek().is_some());
        for frame in frames {
            let (_, time) = frame.clip().unwrap();
            let expected = phase(record, frame.tick);
            assert!(
                (time - expected).abs() < 1.0e-3,
                "{shows:?} at {time}, not {expected}, on {link:?}"
            );
        }
    }

    // The view does not wait for the host: it has the next weapon up first.
    let view = watched.owner.changes();
    let drawn = view.iter().find(|it| it.2 == Some(Action::Draw)).unwrap().0;
    let ticks_down = drawn - f64::from(pressed);
    assert!((17.0..=19.0).contains(&ticks_down), "{ticks_down}");
    let mut frames = watched.owner.seen.iter().zip(watched.owner.body.frames());
    let (_, body) = frames.find(|(seen, _)| seen.at == drawn).unwrap();
    assert_eq!(
        (body.weapon, body.action()),
        (ORIGIN, Some(Action::PutAway)),
        "{link:?}"
    );
}

fn a_shot_waits_for_what_the_body_holds(link: LinkConfig) {
    // At rest it shows on the press.
    let mut watched = settled(Cast::new(timed(200, 0)), link);
    let pressed = watched.press(firing(), 60);
    let fired = |watched: &Watched, on: Option<&str>| {
        let frames = watched.owner.body.frames().iter();
        let on = frames.filter(|frame| frame.weapon == on);
        on.filter(|frame| frame.action() == Some(Action::Fire))
            .count()
    };
    let shown = watched.owner.seen.iter().zip(watched.owner.body.frames());
    let mut shown = shown.filter(|(_, body)| body.action() == Some(Action::Fire));
    assert_eq!(shown.next().unwrap().0.at, f64::from(pressed), "{link:?}");

    // Not through a reload, though the view of a pull the host refuses may.
    watched.short(0, ReloadStyle::Magazine, 1000);
    watched.press(reloading(true), 20);
    watched.owner.clear();
    for _ in 0..20 {
        watched.step(firing());
    }
    assert_eq!(watched.owner.last().action(), Some(Action::Reload));
    assert_eq!(fired(&watched, ORIGIN), 0, "{link:?}");
    watched.idle(120);

    // Nor from the weapon the view alone has up.
    watched.owner.clear();
    watched.press(selecting(1), 1);
    let ready = (0..60).find(|_| {
        watched.idle(1);
        watched.owner.last().frame.weapon.as_deref() == TARGET
    });
    assert!(ready.is_some());
    assert_eq!(watched.owner.body.last().weapon, ORIGIN, "{link:?}");
    watched.step(firing());
    let view = watched.owner.last().action();
    assert_eq!(view, Some(Action::Fire), "{link:?}: the view shows it");
    watched.idle(60);
    assert_eq!(fired(&watched, ORIGIN), 0, "{link:?}");
    // The next one, with the news in, does show.
    watched.press(firing(), 30);
    assert!(fired(&watched, TARGET) > 0, "{link:?}");
}

/// The host refuses the second of two pulls, and the client knows it will.
#[test]
fn a_dry_and_a_silent_pull_show_no_shot() {
    let overheats_at_once = WeaponResource::Heat(HeatResource {
        heat_per_shot: 10.0,
        overheat_at: 10.0,
        cool_per_second: 1.0,
        cool_delay_ms: 0.0,
        overheat_behavior: Default::default(),
    });
    for link in [delayed(75), lossy()] {
        for silent in [false, true] {
            let label = format!("silent {silent}, {link:?}");
            let mut cast = Cast::new(timed(200, 200));
            if silent {
                let heat = overheats_at_once.clone();
                cast.edit(0, |_, weapon| weapon.resource = Some(heat));
            }
            let mut watched = settled(cast, link);
            if !silent {
                let weapon = watched.fixture.host_weapon(0);
                let mut registry = watched.fixture.host.borrow_mut();
                let Ok(ComponentValue::Weapon(weapon)) =
                    registry.get_component_value_mut(weapon, ComponentKind::Weapon)
                else {
                    panic!("the slot holds a weapon")
                };
                weapon.magazine = 1;
            }
            for (pull, shows) in [("first", true), ("second", false)] {
                watched.owner.clear();
                let pulled = watched.fixture.snapshots.len();
                watched.press(firing(), 120);
                let pulls = watched.fixture.snapshots.len() - pulled;
                assert_eq!(pulls, 1, "{label}: the {pull}");
                let view = !watched.owner.showing(Action::Fire).is_empty();
                let mut body = watched.owner.body.frames().iter();
                let body = body.any(|frame| frame.action() == Some(Action::Fire));
                assert_eq!((view, body), (shows, shows), "{label}: the {pull}");
            }
        }
    }
}

/// The reload of the view alone raises its reaction, on the machine of its player.
#[test]
fn a_marks_reaction_is_the_owners_alone() {
    for link in [delayed(75), lossy()] {
        let mut watched = Watched::new(Cast::new(timed(200, 200)), link);
        watched.watch_and_settle(link);
        watched.short(0, ReloadStyle::PerShell, 320);
        watched.clear_logs();
        watched.press(reloading(true), 120);
        let seen = watched.owner.seen.iter();
        let raised: Vec<_> = seen.flat_map(|seen| &seen.frame.view_emits).collect();
        assert_eq!(raised, ["switch-origin/seated"; 3], "{link:?}");
        for (peer, log) in watched.peers() {
            let heard = log.heard("reload_late");
            assert!(!heard.is_empty(), "{peer} plays the reload");
            let raised = log.frames().iter().flat_map(|frame| &frame.raised);
            assert_eq!(raised.count(), 0, "{peer}");
            assert_eq!(log.heard("/view/"), [""; 0], "{peer}");
        }
    }
}
