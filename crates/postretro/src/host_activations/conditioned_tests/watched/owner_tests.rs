// The owning client's first-person weapon: what it takes from the record of a reload
// its host runs, and what that sounds and raises.
// See: context/lib/networking.md §Combat authority

use postretro_foundation::{
    ViewmodelMotionDescriptor, ViewmodelMotionGroup, ViewmodelMotionPose, ViewmodelReloadDip,
};

use super::*;
use WeaponClipAction as Action;

const MARKS: [&str; 4] = ["start", "early", "late", "end"];

pub(super) fn view_marks(weapon: &str, action: &str) -> Vec<String> {
    let marks = MARKS.iter();
    marks
        .map(|mark| format!("{weapon}/view/{action}.{mark}"))
        .collect()
}

/// Metres a weapon of [`dips_right`] dips; its other motions keep to the middle.
pub(super) const ACROSS: f32 = 0.2;

/// The weapon in `slot` dips to the right until the last frame of its reload, on which
/// it begins its way back.
pub(super) fn dips_right(cast: &mut Cast, slot: usize) {
    let mut pose = ViewmodelMotionPose::default();
    pose.position_from_center.right = ACROSS;
    cast.edit(slot, |_, weapon| {
        weapon.viewmodel_motion = Some(ViewmodelMotionDescriptor {
            reload_dip: Some(ViewmodelMotionGroup::On(ViewmodelReloadDip {
                pose,
                ease_in: 0.2,
                ease_out: 0.0,
            })),
            idle_drift: Some(ViewmodelMotionGroup::Off),
            ..Default::default()
        });
    });
}

/// How far through `record` a frame drawn at the host tick `tick` is. Every view clip
/// but `fire` is a second long.
pub(super) fn phase(record: &wire::WireWeaponAction, tick: f64) -> f32 {
    let ms = (tick - f64::from(record.start_tick)) * f64::from(DT) * 1000.0;
    (ms / f64::from(record.duration_ms)).clamp(0.0, 1.0) as f32
}

/// Every frame of `seen` shows `record` at the phase of its own host tick.
#[track_caller]
pub(super) fn assert_on_the_clock(record: &wire::WireWeaponAction, seen: &[&owner::Seen]) {
    assert!(!seen.is_empty());
    for seen in seen {
        let (action, time) = seen.clip().unwrap();
        assert_eq!(action, Action::Reload);
        let expected = phase(record, seen.frame.tick.unwrap());
        assert!(
            (time - expected).abs() < 1.0e-3,
            "{time}, not {expected}, at {}",
            seen.at
        );
    }
}

#[test]
fn a_client_plays_its_own_clips_over_the_hosts_durations() {
    let mut cast = Cast::new(timed(200, 200)).without_clips();
    let mut client = Cast::new(timed(200, 200)).descriptors;
    // The same weapon with another reload clip than the action's own.
    let rifle = client
        .iter_mut()
        .find(|entity| entity.canonical_name.as_deref() == ORIGIN);
    let clips = rifle.unwrap().weapon.as_mut().unwrap().clips.as_mut();
    let view = &mut clips.unwrap().view;
    view.reload.as_mut().unwrap().clip = view.draw.as_ref().unwrap().clip.clone();
    cast.client = Some(client);
    let mut watched = Watched::new(cast, delayed(50));
    watched.idle(60);
    // Not the time the client's copy of the weapon tells it.
    watched.short(0, ReloadStyle::Magazine, 800);
    watched.owner.clear();
    let since = watched.now();
    watched.press(reloading(true), 120);
    let (record, _) = watched.actions_since(since)[0];
    assert_eq!(record.duration_ms, 800);
    let shown = watched.owner.showing(Action::Draw);
    assert!(shown.len() > 40, "{}", shown.len());
    for seen in shown {
        let (_, time) = seen.clip().unwrap();
        let expected = phase(&record, seen.frame.tick.unwrap());
        assert!((time - expected).abs() < 1.0e-3, "{time}, not {expected}");
    }
}

#[test]
fn the_view_reload_starts_from_the_record() {
    for link in [LinkConfig::perfect(), delayed(75), lossy()] {
        for (style, ms, cycles) in [
            (ReloadStyle::Magazine, 1000, 1),
            (ReloadStyle::PerShell, 320, 3),
        ] {
            let label = format!("{style:?} on {link:?}");
            let mut watched = Watched::new(Cast::new(timed(200, 200)), link);
            watched.idle(120);
            watched.short(0, style, ms);
            watched.owner.clear();
            let since = watched.now();
            let pressed = watched.press(reloading(true), 160);
            let actions = watched.actions_since(since);
            assert_eq!(actions.len(), cycles, "{label}");
            let owner = &watched.owner;

            let shown = owner.showing(Action::Reload);
            assert!(
                shown[0].at > f64::from(pressed) || link.delay == 0,
                "{label}"
            );
            assert!(shown[0].now >= actions[0].0.start_tick, "{label}");
            for seen in &shown {
                let tick = seen.frame.tick.unwrap();
                let (_, time) = seen.clip().unwrap();
                // The clock may reach a shell just before the news of it does, and
                // the last one plays on until then.
                let begun = actions
                    .iter()
                    .filter(|(record, _)| (0.0..).contains(&(tick - f64::from(record.start_tick))));
                let news = begun.clone().next_back().unwrap().0.start_tick;
                let mut near = begun
                    .map(|(record, _)| record)
                    .rev()
                    .take(1 + usize::from(tick - f64::from(news) < 6.0));
                assert!(
                    near.any(|record| (time - phase(record, tick)).abs() < 1.0e-3),
                    "{label}: {time} at {tick}, of {actions:?}"
                );
            }
            assert_eq!(
                owner.actions(),
                [Some(Action::Idle), Some(Action::Reload), Some(Action::Idle)],
                "{label}: one unbroken stretch"
            );
            // The first mark was already due when the news came.
            let marks = vec![view_marks("switch-origin", "reload"); cycles].concat();
            assert_eq!(owner.heard("reload"), marks, "{label}");
            assert_eq!(
                owner.keys(),
                [""; 0],
                "{label}: the marks stand in for them"
            );
        }
    }
}

/// The host's reload is of the weapon it has in hand, which is not always the client's.
#[test]
fn a_reload_of_another_weapon_shows_nothing() {
    for twins in [false, true] {
        let mut cast = Cast::new(timed(200, 200));
        if twins {
            let inventory = cast.descriptors[0].inventory.as_mut().unwrap();
            inventory.loadout[1] = SLOT_NAMES[0].to_owned();
        }
        let mut watched = Watched::new(cast, delayed(50));
        watched.idle(60);
        // The host takes the other up, and reloads it once the client holds its first.
        let fixture = &mut watched.fixture;
        resync(fixture, 1, watched.next);
        watched.idle(60);
        watched.short(1, ReloadStyle::Magazine, 1000);
        let since = watched.now();
        watched.step(reloading(true));
        hold(&mut watched, 0);
        watched.idle(1);
        watched.owner.clear();
        watched.idle(100);
        let actions = watched.actions_since(since);
        // The host runs the clock of the weapon the client holds, so this one waits.
        assert!(!actions.is_empty(), "twins {twins}: the host reloads");
        let owner = &watched.owner;
        assert_eq!(owner.actions(), [Some(Action::Idle)], "twins {twins}");
        assert_eq!(owner.heard("reload"), [""; 0], "twins {twins}");
    }
}

/// Put the weapon in `slot` in the client's hand, telling the host nothing.
fn hold(watched: &mut Watched, slot: usize) {
    let Fixture {
        local,
        local_actors,
        ..
    } = &watched.fixture;
    let mut registry = local.borrow_mut();
    let inventory = registry.get_component::<Inventory>(local_actors.pawn);
    let mut inventory = inventory.unwrap().clone();
    inventory.active_slot = slot;
    registry
        .set_component(local_actors.pawn, inventory)
        .unwrap();
}

#[test]
fn a_reload_the_client_never_cut_plays_to_its_end() {
    for link in [delayed(75), lossy()] {
        // Fire held from before the reload press to past its end.
        let mut watched = Watched::new(Cast::new(timed(200, 200)), link);
        watched.idle(120);
        watched.short(0, ReloadStyle::Magazine, 1000);
        watched.owner.clear();
        let since = watched.now();
        let mut command = firing();
        command.reload = true;
        watched.step(command);
        for _ in 0..70 {
            watched.step(held(ActivationLane::Primary, false));
        }
        watched.idle(60);
        let (record, _) = watched.actions_since(since)[0];
        assert_on_the_clock(&record, &watched.owner.showing(Action::Reload));
        let marks = view_marks("switch-origin", "reload");
        assert_eq!(watched.owner.heard("/reload"), marks, "{link:?}");
        let last = watched.owner.showing(Action::Reload).last().unwrap().at;
        let since_then = watched.owner.changes().into_iter().filter(|it| it.0 > last);
        assert!(since_then.count() > 0, "{link:?}: and rests after");

        // A switch the host refuses for as long as the reload runs.
        let mut cast = Cast::new(timed(200, 200));
        cast.edit(0, |_, weapon| weapon.block_during_reload = Some(true));
        let mut watched = Watched::new(cast, link);
        watched.idle(120);
        watched.short(0, ReloadStyle::Magazine, 2000);
        watched.owner.clear();
        let since = watched.now();
        watched.press(reloading(true), 1);
        // Before it hears of the reload.
        watched.press(selecting(1), 200);
        let (record, _) = watched.actions_since(since)[0];
        assert_on_the_clock(&record, &watched.owner.showing(Action::Reload));
        // What went by while the switch hid it stays unheard.
        let heard = watched.owner.heard("/reload");
        assert_eq!(heard, marks[1..], "{link:?}");
        let expected = [Action::Idle, Action::PutAway, Action::Reload, Action::Idle];
        assert_eq!(watched.owner.actions(), expected.map(Some), "{link:?}");
        assert_eq!(watched.owner.last().frame.weapon.as_deref(), ORIGIN);
    }
}

/// With no view clip the stand-ins move and the keys play. With them all, neither does.
#[test]
fn a_clients_clips_take_over_from_its_stand_ins_and_keys() {
    let run = |cast: Cast| {
        let mut watched = Watched::new(cast, delayed(50));
        watched.idle(60);
        watched.short(0, ReloadStyle::Magazine, 1000);
        watched.owner.clear();
        watched.press(reloading(true), 100);
        watched.press(selecting(1), 60);
        watched
    };
    let clips = run(Cast::new(timed(300, 300)));
    let still = clips.owner.seen[0].frame.moved;
    for seen in &clips.owner.seen {
        let moved = seen.frame.moved;
        assert!(moved.abs_diff_eq(still, 1.0e-5), "{moved} at {}", seen.at);
        let resolved = seen.frame.resolved;
        assert!(resolved.reload && resolved.draw && resolved.put_away && resolved.idle);
    }
    let emits: Vec<_> = clips.owner.seen.iter().collect();
    let emits: Vec<_> = emits
        .iter()
        .flat_map(|seen| seen.frame.view_emits.clone())
        .collect();
    assert_eq!(emits, ["switch-origin/seated"], "raised once");

    let bare = run(Cast::new(timed(300, 300))
        .with_view(0, &[])
        .with_view(1, &[]));
    let shown = bare.owner.actions();
    assert!(shown.iter().all(Option::is_none), "{shown:?}");
    let lowest = bare.owner.seen.iter().map(|seen| seen.frame.moved.w_axis.y);
    assert!(lowest.fold(0.0, f32::min) < -0.05, "the stand-in lowers it");
    assert_eq!(bare.owner.keys(), ["reload_started", "reload_completed"]);
}

/// Each alone turns off what it replaces, and every other stand-in goes on.
#[test]
fn each_clip_of_a_client_replaces_only_its_own_stand_in() {
    for only in [Action::Reload, Action::PutAway, Action::Draw, Action::Idle] {
        let cast = Cast::new(timed(300, 300));
        let mut cast = cast.with_view(0, &[only]).with_view(1, &[only]);
        dips_right(&mut cast, 0);
        let mut watched = Watched::new(cast, delayed(50));
        watched.idle(60);
        watched.short(0, ReloadStyle::Magazine, 1000);
        watched.owner.clear();
        let lowest = |watched: &Watched, weapon: Option<&str>| {
            let seen = watched.owner.seen.iter();
            let of_it = seen.filter(|seen| seen.frame.weapon.as_deref() == weapon);
            of_it.fold(0.0, |low: f32, seen| low.min(seen.frame.moved.w_axis.y))
        };
        watched.press(reloading(true), 100);
        let mut seen = watched.owner.seen.iter();
        let dipped = seen.any(|seen| seen.frame.moved.w_axis.x > 0.9 * ACROSS);
        assert_eq!(dipped, only != Action::Reload, "{only:?}");
        let keys = watched.owner.keys();
        assert_eq!(
            keys.is_empty(),
            only == Action::Reload,
            "{only:?}: {keys:?}"
        );

        watched.owner.clear();
        watched.press(selecting(1), 60);
        let lowered = lowest(&watched, ORIGIN) < -0.05;
        assert_eq!(lowered, only != Action::PutAway, "{only:?}");
        let raised = lowest(&watched, TARGET) < -0.05;
        assert_eq!(raised, only != Action::Draw, "{only:?}");
    }
}

/// Through a reload and at rest, with frames between ticks.
#[test]
fn a_clients_steady_frames_allocate_nothing() {
    use crate::alloc_probe::AllocSnapshot;

    let mut watched = Watched::new(Cast::new(timed(200, 200)), delayed(50));
    watched.idle(60);
    watched.short(0, ReloadStyle::Magazine, 1500);
    watched.press(reloading(true), 30);
    let mut reloading = 0;
    let mut resting = 0;
    for _ in 0..120 {
        watched.idle(1);
        for alpha in [0.25, 0.5, 0.75] {
            let probe = AllocSnapshot::arm();
            watched.fixture.present_owner(alpha, 0.25 * DT);
            assert_eq!(probe.allocs_since(), 0, "alpha {alpha}");
        }
        match watched.owner.last().action() {
            Some(Action::Reload) => reloading += 1,
            _ => resting += 1,
        }
    }
    assert!(reloading > 30 && resting > 30, "{reloading}, {resting}");
}
