// A reload of the mod in the middle of a reload of the weapon, on every machine at once:
// each plays its own content over the same host record.
// See: context/lib/entity_model.md §Components (Weapon clips)

use postretro_foundation::WeaponClips;

use super::owner_cut_tests::{before_a_reload, kept_through_reloads};
use super::owner_tests::{phase, view_marks};
use super::*;
use crate::weapon_actions::machine_test_fixtures::STATES;
use WeaponClipAction as Action;

const LINKS: [fn() -> LinkConfig; 3] = [LinkConfig::perfect, || delayed(75), lossy];

/// Edit the clips of the weapon in the first slot, in the content of every machine.
fn reload_mod(watched: &Watched, edit: impl Fn(&mut Option<WeaponClips>)) {
    let owner = watched.fixture.owner.as_ref().unwrap();
    let watchers = watched.watchers.iter().map(|watcher| &watcher.content);
    for content in watchers.chain([&watched.host.content, &owner.content]) {
        let mut content = content.data_registry.borrow_mut();
        let mut entities = content.entities.clone();
        let mut named = entities.iter_mut();
        let weapon = named.find(|entity| entity.canonical_name.as_deref() == ORIGIN);
        edit(&mut weapon.unwrap().weapon.as_mut().unwrap().clips);
        content.replace_entity_types(entities);
    }
}

/// Have the weapon's reload play the clip of `clip`'s, in its view and on the body.
fn reload_plays(watched: &Watched, clip: Action) {
    let (state, _) = STATES.iter().find(|(_, of)| *of == clip).unwrap();
    reload_mod(watched, |clips| {
        let clips = clips.as_mut().unwrap();
        clips.body.reload.as_mut().unwrap().state = (*state).to_owned();
        clips.view.reload.as_mut().unwrap().clip = (*state).to_owned();
    });
}

/// Every peer 40 ticks into a two-second reload it has heard of.
fn mid_reload(link: LinkConfig) -> Watched {
    let mut watched = Watched::new(Cast::new(timed(200, 200)), link);
    watched.watch_and_settle(link);
    watched.short(0, ReloadStyle::Magazine, 2000);
    watched.press(reloading(true), 40);
    for (peer, log) in watched.peers() {
        assert_eq!(log.last().action(), Some(Action::Reload), "{peer}");
    }
    assert_eq!(watched.owner.last().action(), Some(Action::Reload));
    watched
}

#[test]
fn a_renamed_clip_keeps_its_progress_on_every_peer() {
    for link in LINKS.map(|link| link()) {
        let mut watched = mid_reload(link);
        let record = watched.record().unwrap();
        let mut renamed = watched.owner.seen.len();
        let mut drawn = watched.watchers[0].log.frames().len();
        for tick in 0..150 {
            let clip = [Action::Draw, Action::Reload][tick % 2];
            reload_plays(&watched, clip);
            watched.step(neutral());
            for (peer, log) in watched.peers() {
                let frame = log.last();
                if frame.tick < f64::from(record.start_tick) + 119.0 {
                    let (shown, time) = frame.clip().unwrap();
                    assert_eq!(shown, clip, "{peer} at {}, {link:?}", frame.tick);
                    let expected = phase(&record, frame.tick);
                    assert!((time - expected).abs() < 1.0e-3, "{peer}: {time}");
                    drawn += 1;
                }
            }
            for seen in &watched.owner.seen[renamed..] {
                let tick = seen.frame.tick.unwrap();
                if tick < f64::from(record.start_tick) + 119.0 {
                    let (shown, time) = seen.clip().unwrap();
                    assert_eq!(shown, clip, "at {tick}, {link:?}");
                    let expected = phase(&record, tick);
                    assert!((time - expected).abs() < 1.0e-3, "{time}, not {expected}");
                }
            }
            renamed = watched.owner.seen.len();
        }
        assert!(drawn > 0);
        for (peer, log) in watched.peers() {
            let marks = ["start", "early", "late", "end"];
            let marks = marks.map(|mark| format!("switch-origin/reload_{mark}"));
            assert_eq!(log.heard("/reload"), marks, "{peer}, {link:?}");
            assert_eq!(log.last().action(), Some(Action::Idle), "{peer}");
        }
        let marks = view_marks("switch-origin", "reload");
        assert_eq!(watched.owner.heard("/reload"), marks, "{link:?}");
        assert_eq!(watched.owner.keys(), [""; 0]);
    }
}

#[test]
fn a_removed_entry_ends_the_action_on_every_peer_until_it_returns() {
    for link in LINKS.map(|link| link()) {
        for returns in [false, true] {
            let label = format!("returns {returns}, {link:?}");
            let mut watched = mid_reload(link);
            let record = watched.record().unwrap();
            watched.clear_logs();
            reload_mod(&watched, |clips| {
                let clips = clips.as_mut().unwrap();
                (clips.body.reload, clips.view.reload) = (None, None);
            });
            watched.idle(20);
            for (peer, log) in watched.peers() {
                for frame in log.frames() {
                    assert_eq!(frame.action(), Some(Action::Idle), "{peer}, {label}");
                }
            }
            for seen in &watched.owner.seen {
                assert_eq!(seen.action(), Some(Action::Idle), "{label}");
                assert_eq!(seen.body_action(), Some(Action::Idle), "{label}");
                assert!(!seen.frame.resolved.reload, "the dip is back, {label}");
                assert!(seen.frame.meter.1, "the reload itself goes on, {label}");
            }
            if returns {
                let whole = Cast::new(timed(200, 200)).descriptors;
                let mut whole = whole.into_iter();
                let whole = whole.find(|entity| entity.canonical_name.as_deref() == ORIGIN);
                let whole = whole.unwrap().weapon.unwrap().clips;
                reload_mod(&watched, |clips| clips.clone_from(&whole));
                watched.idle(1);
                for (peer, log) in watched.peers() {
                    let (action, time) = log.last().clip().unwrap();
                    assert_eq!(action, Action::Reload, "{peer}, {label}");
                    let expected = phase(&record, log.last().tick);
                    assert!((time - expected).abs() < 1.0e-3, "{peer}: {time}, {label}");
                }
                let seen = watched.owner.last();
                let expected = phase(&record, seen.frame.tick.unwrap());
                assert!(
                    (seen.clip().unwrap().1 - expected).abs() < 1.0e-3,
                    "{label}"
                );
            }
            watched.idle(100);
            let (body, view, completes): (&[&str], _, _) = if returns {
                (&["late", "end"], 2, 0)
            } else {
                (&[], 4, 1)
            };
            for (peer, log) in watched.peers() {
                let marks: Vec<_> = body
                    .iter()
                    .map(|mark| format!("switch-origin/reload_{mark}"))
                    .collect();
                assert_eq!(log.heard("/reload_"), {
                    let mut marks = marks;
                    if completes == 1 && peer == "host seat" {
                        marks.push("switch-origin/keys/reload_complete".to_owned());
                    }
                    marks
                });
            }
            let marks = view_marks("switch-origin", "reload");
            assert_eq!(
                watched.owner.heard("/view/reload"),
                marks[view..],
                "{label}"
            );
            assert_eq!(watched.owner.keys().len(), completes, "{label}");
        }
    }
}

/// The mod reloads between the press that cuts the reload and the host's answer to it.
#[test]
fn a_pending_cut_outlives_a_reload_of_the_mod() {
    for link in LINKS.map(|link| link()) {
        let cast = Cast::new(timed(200, 200));
        let mut watched = before_a_reload(cast, link, ReloadStyle::Magazine, 2000);
        watched.press(reloading(true), 40);
        let switches = watched.fixture.switch_receive.as_mut().unwrap();
        switches.hold_declarations = true;
        watched.press(selecting(1), 4);
        watched.owner.clear();
        reload_plays(&watched, Action::Fire);
        watched.idle(40);
        assert!(watched.record().is_some(), "the host reloads on");
        watched.fixture.release_switch_declarations();
        watched.idle(100);
        let expected = [Action::PutAway, Action::Draw, Action::Idle];
        assert_eq!(watched.owner.actions(), expected.map(Some), "{link:?}");
        assert_eq!(watched.owner.heard("/reload"), [""; 0], "{link:?}");
    }

    // A refusal uncovers the reload on the clip it has by then.
    for link in [delayed(75), lossy()] {
        let cast = kept_through_reloads(timed(1000, 1000), 0);
        let mut watched = before_a_reload(cast, link, ReloadStyle::Magazine, 2000);
        let since = watched.now();
        watched.press(reloading(true), 1);
        let pressed = watched.press(selecting(1), 3);
        reload_plays(&watched, Action::Draw);
        watched.idle(160);
        let (record, _) = watched.actions_since(since)[0];
        let changes = watched.owner.changes();
        let from = changes.iter().position(|it| it.0 >= f64::from(pressed));
        let shown: Vec<_> = changes[from.unwrap()..].iter().map(|it| it.2).collect();
        let expected = [Action::PutAway, Action::Draw, Action::Idle];
        assert_eq!(shown, expected.map(Some), "{link:?}");
        for seen in watched.owner.showing(Action::Draw) {
            let expected = phase(&record, seen.frame.tick.unwrap());
            assert!((seen.clip().unwrap().1 - expected).abs() < 1.0e-3);
        }
        let marks = view_marks("switch-origin", "reload");
        assert_eq!(watched.owner.heard("/reload"), marks[1..], "{link:?}");
    }
}
