// The owning client's input over the reload its host runs: what the view shows from
// the press to the answer, and what an accept and a refusal make of it.

use super::owner_tests::{assert_on_the_clock, view_marks};
use super::*;
use WeaponClipAction as Action;

const LINKS: [fn() -> LinkConfig; 3] = [LinkConfig::perfect, || delayed(75), lossy];

/// The first weapon needs rounds, and nothing keeps it in hand through a reload.
pub(super) fn before_a_reload(
    cast: Cast,
    link: LinkConfig,
    style: ReloadStyle,
    ms: u32,
) -> Watched {
    let mut watched = Watched::new(cast, link);
    watched.idle(120);
    watched.short(0, style, ms);
    watched.owner.clear();
    watched
}

/// The host refuses to put the weapon in `slot` away while it reloads.
pub(super) fn kept_through_reloads(timings: SlotTimings, slot: usize) -> Cast {
    let mut cast = Cast::new(timings);
    cast.edit(slot, |_, weapon| weapon.block_during_reload = Some(true));
    cast
}

/// The host has no weapon in `slot`, which the shooter has yet to hear.
fn lose_on_the_host(watched: &mut Watched, slot: usize) {
    let gone = watched.fixture.host_weapon(slot);
    watched.fixture.host.borrow_mut().despawn(gone).unwrap();
    watched.fixture.hold_tuning_updates();
}

#[track_caller]
fn assert_no_reload_from(watched: &Watched, from: u32, label: &str) {
    for seen in &watched.owner.seen {
        if seen.at >= f64::from(from) {
            assert_ne!(
                seen.action(),
                Some(Action::Reload),
                "{label} at {}",
                seen.at
            );
            let sounds = &seen.frame.view_sounds;
            assert!(
                sounds.iter().all(|sound| !sound.contains("/reload")),
                "{label}: {sounds:?} at {}",
                seen.at
            );
        }
    }
    assert_eq!(watched.owner.keys(), [""; 0], "{label}");
}

#[test]
fn a_pending_cut_outranks_the_record() {
    for link in LINKS.map(|link| link()) {
        a_switch_outranks_it(link);
        a_shot_outranks_the_next_shell(link);
        a_reload_after_the_cut_shows(link);
    }
}

/// Pressed with the record in the view and before its news, answered at once and late.
fn a_switch_outranks_it(link: LinkConfig) {
    for heard in [true, false] {
        for held in [false, true] {
            let label = format!("heard {heard}, held {held}, {link:?}");
            let cast = Cast::new(timed(200, 200));
            let mut watched = before_a_reload(cast, link, ReloadStyle::Magazine, 2000);
            let since = watched.now();
            watched.press(reloading(true), if heard { 40 } else { 1 });
            if heard {
                assert_eq!(
                    watched.owner.last().action(),
                    Some(Action::Reload),
                    "{label}"
                );
            }
            let switches = watched.fixture.switch_receive.as_mut().unwrap();
            switches.hold_declarations = held;
            let pressed = watched.press(selecting(1), 1);
            watched.idle(40);
            if held {
                assert!(watched.record().is_some(), "{label}: the host reloads on");
                watched.fixture.release_switch_declarations();
            }
            watched.idle(100);
            assert!(!watched.actions_since(since).is_empty(), "{label}");
            assert_no_reload_from(&watched, pressed, &label);
            let changes = watched.owner.changes();
            let from = changes.iter().position(|it| it.0 >= f64::from(pressed));
            let shown = &changes[from.unwrap()..];
            let shown: Vec<_> = shown.iter().map(|&(_, w, a)| (Some(w), a)).collect();
            assert_eq!(
                shown,
                [
                    (ORIGIN, Some(Action::PutAway)),
                    (TARGET, Some(Action::Draw)),
                    (TARGET, Some(Action::Idle)),
                ],
                "{label}"
            );
            assert_eq!(watched.owner.heard("putAway").len(), 4, "{label}");
            assert_eq!(watched.owner.heard("draw").len(), 4, "{label}");
        }
    }
}

/// The host has gone on to another shell by the time the shot reaches it.
fn a_shot_outranks_the_next_shell(link: LinkConfig) {
    let mut unheard = 0;
    for into in 20..40 {
        let label = format!("{into} ticks in, {link:?}");
        let cast = Cast::new(timed(200, 200));
        let mut watched = before_a_reload(cast, link, ReloadStyle::PerShell, 320);
        let since = watched.now();
        watched.press(reloading(true), into);
        let shells = watched.actions_since(since).len();
        let pressed = watched.press(firing(), 100);
        let actions = watched.actions_since(since);
        unheard += usize::from(actions.len() > shells + 1);
        // What it had reached by the press it still owed: a shell's end and the next
        // one's start at most.
        assert_no_reload_from(&watched, pressed + 1, &label);
        let at_the_press = watched.owner.seen.iter();
        let mut at_the_press = at_the_press.filter(|seen| seen.at == f64::from(pressed));
        let owed = &at_the_press.next().unwrap().frame.view_sounds;
        let owed = owed.iter().filter(|sound| sound.contains("/reload"));
        assert!(owed.count() <= 2, "{label}");
        let shown = watched.owner.showing(Action::Fire);
        assert!((f64::from(pressed)..f64::from(pressed) + 1.0).contains(&shown[0].at));
        // Its clip is half as long as the times of its marks reach.
        let marks = view_marks("switch-origin", "fire");
        assert_eq!(watched.owner.heard("/view/fire"), marks[..2], "{label}");
    }
    assert!(unheard > 0 || link.delay == 0, "no shell began unheard");
}

/// It starts past the tick the host took the cut on.
fn a_reload_after_the_cut_shows(link: LinkConfig) {
    let cast = Cast::new(timed(100, 100));
    let mut watched = before_a_reload(cast, link, ReloadStyle::Magazine, 1000);
    watched.press(reloading(true), 30);
    watched.press(selecting(1), 60);
    watched.press(selecting(0), 60);
    watched.owner.clear();
    let since = watched.now();
    watched.press(reloading(true), 120);
    let (record, _) = watched.actions_since(since)[0];
    assert_on_the_clock(&record, &watched.owner.showing(Action::Reload));
    let marks = view_marks("switch-origin", "reload");
    assert_eq!(watched.owner.heard("/reload"), marks, "{link:?}");
}

/// The first weapon keeps its reload through a resync, and goes on with it once it is
/// up again, from a start before the tick the host took the switch back on.
#[test]
fn a_reload_the_host_resumes_shows_after_the_draw() {
    for link in LINKS.map(|link| link()) {
        let cast = Cast::new(timed(200, 200));
        let mut watched = before_a_reload(cast, link, ReloadStyle::Magazine, 2000);
        watched.press(reloading(true), 40);
        resync(&mut watched.fixture, 1, watched.next);
        watched.idle(40);
        watched.owner.clear();
        watched.press(selecting(0), 160);
        let mut actions = watched.owner.actions();
        // It rests until the news of it, which the host's own draw holds back.
        actions.remove(2);
        let expected = [Action::PutAway, Action::Draw, Action::Reload, Action::Idle];
        assert_eq!(actions, expected.map(Some), "{link:?}");
        let marks = view_marks("switch-origin", "reload");
        assert_eq!(watched.owner.heard("/reload"), marks[2..], "{link:?}");
    }
}

#[test]
fn a_refusal_mid_lower_returns_to_the_record() {
    for link in [delayed(75), lossy()] {
        for heard in [true, false] {
            let label = format!("heard {heard}, {link:?}");
            let cast = kept_through_reloads(timed(1000, 1000), 0);
            let mut watched = before_a_reload(cast, link, ReloadStyle::Magazine, 2000);
            let since = watched.now();
            watched.press(reloading(true), if heard { 70 } else { 1 });
            if heard {
                // Its copy lets the weapon go.
                let mut registry = watched.fixture.local.borrow_mut();
                let weapon = crate::local_active_wieldable(&registry).unwrap().1;
                let Ok(ComponentValue::Weapon(weapon)) =
                    registry.get_component_value_mut(weapon, ComponentKind::Weapon)
                else {
                    panic!("the client holds a weapon")
                };
                weapon.block_during_reload = Some(false);
            }
            let pressed = watched.press(selecting(1), 160);
            let (record, _) = watched.actions_since(since)[0];
            let owner = &watched.owner;

            let changes = owner.changes();
            let from = changes.iter().position(|it| it.0 >= f64::from(pressed));
            let shown: Vec<_> = changes[from.unwrap()..].iter().map(|it| it.2).collect();
            let expected = [Action::PutAway, Action::Reload, Action::Idle];
            assert_eq!(shown, expected.map(Some), "{label}");
            // Of the second it lasts, the answer cut it before the first third or so.
            let lowered = owner.heard("putAway").len();
            assert!((1..4).contains(&lowered), "{label}: {lowered}");

            let mut seen = owner.seen.iter();
            let after = seen.by_ref().skip_while(|seen| seen.at < pressed.into());
            let mut after = after.skip_while(|seen| seen.action() == Some(Action::PutAway));
            let first = after.next().unwrap();
            assert!(first.fades(), "{label}");
            assert_on_the_clock(&record, &[first]);
            // Its passed marks were heard before the press or never.
            let heard_of_it = owner.heard("/reload");
            let marks = view_marks("switch-origin", "reload");
            assert_eq!(heard_of_it, marks[usize::from(!heard)..], "{label}");
        }

        let label = format!("no reload, {link:?}");
        let cast = Cast::new(timed(1000, 1000));
        let mut watched = Watched::new(cast, link);
        watched.idle(120);
        lose_on_the_host(&mut watched, 1);
        watched.owner.clear();
        watched.press(selecting(1), 120);
        let owner = &watched.owner;
        let shown = [Action::PutAway, Action::Idle];
        assert_eq!(owner.actions(), shown.map(Some), "{label}");
        let first = &owner.showing(Action::Idle)[0];
        assert!(first.fades(), "{label}");
        let lowered = owner.heard("putAway").len();
        assert!((1..4).contains(&lowered), "{label}: {lowered}");
        assert_eq!(owner.last().frame.weapon.as_deref(), ORIGIN, "{label}");
    }
}

#[test]
fn a_refusal_after_the_draw_restores_the_old_weapon() {
    for link in [delayed(75), lossy()] {
        for lower_ms in [0, 50] {
            let label = format!("lower {lower_ms}, {link:?}");
            let cast = kept_through_reloads(timed(lower_ms, 1000), 0);
            let mut watched = before_a_reload(cast, link, ReloadStyle::Magazine, 2000);
            let since = watched.now();
            watched.press(reloading(true), 1);
            watched.press(selecting(1), 160);
            // The host stops its clock for as long as the client holds the other.
            let (record, _) = *watched.actions_since(since).last().unwrap();
            let owner = &watched.owner;
            let shown: Vec<_> = owner
                .changes()
                .into_iter()
                .map(|(_, weapon, action)| (Some(weapon), action))
                .collect();
            let draw = (TARGET, Some(Action::Draw));
            let at = shown.iter().position(|shown| *shown == draw);
            assert_eq!(
                shown[at.unwrap() + 1..],
                [(ORIGIN, Some(Action::Reload)), (ORIGIN, Some(Action::Idle))],
                "{label}: {shown:?}"
            );
            let back = owner.showing(Action::Reload);
            assert!(!back[0].fades(), "{label}: the weapon is another");
            let (_, time) = back[0].clip().unwrap();
            assert!((0.0..0.15).contains(&time), "{label}: {time}");
            assert_on_the_clock(&record, &back[12..]);
            let drawn = owner.heard("draw").len();
            assert!((1..4).contains(&drawn), "{label}: {drawn}");
            let marks = view_marks("switch-origin", "reload");
            assert_eq!(owner.heard("/reload"), marks[1..], "{label}");
            for sounds in [owner.heard("draw"), owner.heard("putAway")] {
                let mut once = sounds.clone();
                once.dedup();
                assert_eq!(once, sounds, "{label}");
            }

            // With nothing running it is back on its pose.
            let cast = Cast::new(timed(lower_ms, 1000));
            let mut watched = Watched::new(cast, link);
            watched.idle(120);
            lose_on_the_host(&mut watched, 1);
            watched.press(selecting(1), 120);
            let owner = &watched.owner;
            let last = owner.changes().into_iter().next_back().unwrap();
            assert_eq!(
                (Some(last.1), last.2),
                (ORIGIN, Some(Action::Idle)),
                "{label}"
            );
            let back = owner.seen.iter().find(|seen| seen.at == last.0).unwrap();
            assert!(!back.fades(), "{label}");
        }
    }
}
