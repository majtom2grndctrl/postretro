// News that comes after the frames it tells of: a body's change drawn late, and a
// refusal that settles with no frame between it and the shooter's next input.

use postretro_entities::components::mesh::ActionFrom;

use super::owner_cut_tests::before_a_reload;
use super::*;
use WeaponClipAction as Action;

const BODY_FADE_MS: f32 = 100.0;
const LOWER_MS: u32 = 300;
const RAISE_MS: u32 = 250;
/// As long as the clip itself.
const RELOAD_MS: u32 = 1000;

/// How far a tick moves `action`'s clip.
fn a_tick_of(action: Action) -> f32 {
    let lasts_ms = match action {
        Action::PutAway => LOWER_MS,
        Action::Draw => RAISE_MS,
        Action::Reload => RELOAD_MS,
        Action::Fire | Action::Idle => 1000,
    };
    DT * 1000.0 / lasts_ms as f32
}

/// Assert that every fade `log` began leaves from the pose its last frame drew, moved on
/// by no more than the time since, or from the last pose of an action that ran out.
/// Returns how many began, and how many of them cut another short.
#[track_caller]
fn assert_fades_leave_what_was_drawn(log: &Log, label: &str) -> (usize, usize) {
    let (mut begun, mut cut_short) = (0, 0);
    for pair in log.frames().windows(2) {
        let (last, frame) = (&pair[0], &pair[1]);
        let (Some(was), Some(shown)) = (last.layer.blend(), frame.layer.blend()) else {
            continue;
        };
        if let Some(cut) = frame.layer.interrupt() {
            let goes_on = last.layer.interrupt().is_some_and(|it| it.tag == cut.tag);
            if !goes_on {
                assert_eq!(cut.previous, was, "{label} at {}", frame.tick);
                begun += 1;
                cut_short += 1;
            }
            continue;
        }
        let ActionFrom::Clip(from) = shown.from() else {
            continue;
        };
        if was.from() == shown.from() {
            continue;
        }
        let drawn = was.to().expect("every weapon has every clip");
        let (action, _) = last.clip().unwrap();
        assert_eq!(
            from.clip_index, drawn.clip_index,
            "{label} at {}",
            frame.tick
        );
        let moved = from.time - drawn.time;
        // Past its end the idle clip starts over.
        let moved = if moved < -0.5 { moved + 1.0 } else { moved };
        // One that ends within two ticks of its time has run out, and shows its end.
        let fitted = !matches!(action, Action::Fire | Action::Idle);
        let early = if fitted && from.time == 1.0 { 2.0 } else { 0.0 };
        let ticks = (frame.tick - last.tick).max(0.0) as f32 + early;
        let most = ticks * a_tick_of(action) + 1.0e-4;
        assert!(
            (-1.0e-4..=most).contains(&moved),
            "{label} at {}: it leaves {moved} s from what was drawn",
            frame.tick
        );
        begun += 1;
    }
    (begun, cut_short)
}

/// The watcher level with the host hears of each change after frames that drew the old
/// clip going on.
#[test]
fn a_body_told_late_fades_from_the_pose_it_was_drawn_in() {
    let mut cast = Cast::new(timed(LOWER_MS, RAISE_MS));
    let states = &mut cast.descriptors[0].mesh.as_mut().unwrap().animations;
    for state in states.values_mut() {
        state.crossfade_ms = BODY_FADE_MS;
    }
    let mut watched = Watched::new(cast, lossy());
    let near = watched.watch_and_settle(lossy());
    watched.watch_and_settle(lossy());
    watched.watchers[near].clock = Clock::Behind(0.0);
    watched.idle(120);
    watched.short(0, ReloadStyle::Magazine, RELOAD_MS);
    watched.clear_logs();
    let since = watched.now();
    // A reload cut once its fade is over and one cut during it, and a shot.
    watched.press(reloading(true), 30);
    watched.press(selecting(1), 90);
    watched.press(firing(), 12);
    watched.press(selecting(0), 90);
    watched.press(reloading(true), 4);
    watched.press(selecting(1), 90);

    let reloads: Vec<u32> = watched
        .actions_since(since)
        .iter()
        .filter(|(record, _)| record.kind == wire::WireWeaponActionKind::Reload)
        .map(|(record, _)| record.start_tick)
        .collect();
    assert_eq!(reloads.len(), 2);
    let first_drawn = |start: u32| {
        let mut frames = watched.watchers[near].log.frames().iter();
        let start = f64::from(start);
        let shown = frames
            .find(|frame| frame.tick >= start && frame.action() == Some(Action::Reload))
            .expect("the watcher draws the reload");
        shown.tick - start
    };
    assert!(first_drawn(reloads[0]) >= 2.0, "the news came in time");

    let own = ("own body".to_owned(), &watched.owner.body);
    let mut cut_short = 0;
    for (peer, log) in watched.peers().chain([own]) {
        let (begun, cut) = assert_fades_leave_what_was_drawn(log, &peer);
        assert!(begun >= 6, "{peer}: {begun} fades");
        cut_short += cut;
    }
    assert!(cut_short > 0, "no fade cut another short");
}

/// The shooter, whose second weapon the host has lost, takes it up on the press. The
/// refusal has just given the first back, reloading if `reloads`, on a tick that drew no
/// frame.
fn refused_unseen(reloads: bool) -> Watched {
    // Every other tick draws, and the refusal takes as long to come from any of them.
    for lead in 0..4 {
        let cast = Cast::new(timed(0, 0));
        let mut watched = before_a_reload(cast, delayed(75), ReloadStyle::Magazine, 2000);
        let gone = watched.fixture.host_weapon(1);
        watched.fixture.host.borrow_mut().despawn(gone).unwrap();
        watched.fixture.hold_tuning_updates();
        watched.ticks_a_frame = 2;
        watched.idle(lead);
        if reloads {
            watched.press(reloading(true), 40);
        }
        watched.press(selecting(1), 1);
        let refused = (0..60).any(|_| {
            watched.idle(1);
            let switches = watched.fixture.switch_receive.as_ref().unwrap();
            let mut settled = switches.resolutions.iter();
            settled.any(|it| matches!(it, netcode::CurrentSwitchResolution::Refused { .. }))
        });
        assert!(refused, "the host has no such weapon");
        let last = watched.owner.last();
        if last.at < f64::from(watched.next - 1) {
            assert_eq!(last.frame.weapon.as_deref(), TARGET);
            return watched;
        }
    }
    panic!("a frame showed the refusal every time");
}

/// The press cuts the reload of the weapon it puts away, though the view last had the
/// refused one in hand.
#[test]
fn a_press_on_the_tick_of_a_refusal_cuts_the_weapon_given_back() {
    let mut watched = refused_unseen(true);
    let pressed = watched.press(selecting(2), 1);
    watched.press(selecting(0), 100);
    let seen = watched.owner.seen.iter();
    let after: Vec<_> = seen.filter(|seen| seen.at >= f64::from(pressed)).collect();
    let back = after
        .iter()
        .find(|seen| seen.frame.weapon.as_deref() == ORIGIN)
        .expect("the first weapon is up again");
    assert_eq!(
        back.body_action(),
        Some(Action::Reload),
        "the news of the cut is still to come"
    );
    for seen in after {
        assert_ne!(seen.action(), Some(Action::Reload), "at {}", seen.at);
    }
}

/// The weapon given back fires at once, and its shot is not lost with the refused one.
#[test]
fn a_shot_on_the_tick_of_a_refusal_shows() {
    let mut watched = refused_unseen(false);
    let pressed = watched.press(firing(), 1);
    let seen = watched.owner.last();
    assert_eq!(seen.at, f64::from(pressed));
    assert_eq!(seen.frame.weapon.as_deref(), ORIGIN);
    assert_eq!(seen.action(), Some(Action::Fire));
}
