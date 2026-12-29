// The action track on its own: what shows, which events it pays, and its fades, over
// hand-written facts at ten milliseconds a tick.
// See: context/lib/testing_guide.md

use postretro_entities::components::mesh::{ActionBlend, ActionFrom};
use postretro_foundation::{ActivationAction, WeaponClipAction};
use proptest::prelude::*;

use super::*;
use crate::alloc_probe::AllocSnapshot;
use WeaponClipAction as Action;

const TICK: f32 = 0.01;
const RIFLE: WeaponKey = WeaponKey(0);
const SHOTGUN: WeaponKey = WeaponKey(1);
const EPSILON: f32 = 1.0e-4;

#[derive(Debug, Clone)]
struct TestEntry {
    clip_index: usize,
    length: f32,
    crossfade_ms: f32,
    events: Vec<ClipEvent>,
}

/// What each weapon plays, and a track playing it.
struct Rig {
    entries: Vec<((WeaponKey, Action), TestEntry)>,
    track: ActionTrack,
}

/// `action`'s clip on either weapon.
fn clip_of(weapon: WeaponKey, action: Action) -> usize {
    let actions = Action::ALL.iter().position(|&other| other == action);
    weapon.0 as usize * 10 + actions.unwrap()
}

impl Rig {
    /// Both weapons play a one-second clip with no fade for every action, marked at
    /// its start, middle and end.
    fn new(fades: FadePolicy) -> Self {
        let marks = [("start", 0.0), ("middle", 0.5), ("end", 1.0)];
        let events = marks.map(|(name, time)| ClipEvent {
            name: name.to_owned(),
            time,
            end: None,
        });
        let entry = |weapon, action| TestEntry {
            clip_index: clip_of(weapon, action),
            length: 1.0,
            crossfade_ms: 0.0,
            events: events.to_vec(),
        };
        let mut rig = Self {
            entries: Vec::new(),
            track: ActionTrack::new(fades),
        };
        for weapon in [RIFLE, SHOTGUN] {
            for action in Action::ALL {
                rig.entries.push(((weapon, action), entry(weapon, action)));
            }
        }
        rig.track.push(0.0, ActionFact::Weapon(Some(RIFLE), None));
        rig
    }

    fn body() -> Self {
        Self::new(FadePolicy::EveryChange)
    }

    fn entry(&mut self, weapon: WeaponKey, action: Action) -> &mut TestEntry {
        let mut entries = self.entries.iter_mut();
        let found = entries.find(|(key, _)| *key == (weapon, action));
        &mut found.expect("the entry is authored").1
    }

    fn without(mut self, actions: &[Action]) -> Self {
        self.entries.retain(|((_, of), _)| !actions.contains(of));
        self
    }

    fn at(&mut self, now: f64) -> (ActionLayer, Vec<String>) {
        let entries = &self.entries;
        let mut fired = Vec::new();
        let layer = self.track.evaluate(
            now,
            TICK,
            |weapon, plays| find(entries, weapon, plays.weapon_clip()?),
            |event| fired.push(format!("{}.{}", key_of(event.action), event.event)),
        );
        (layer, fired)
    }

    fn fired_by(&mut self, now: f64) -> Vec<String> {
        self.at(now).1
    }

    /// The clip and time shown at `now`.
    fn shown(&mut self, now: f64) -> Option<(usize, f32)> {
        let to = self.at(now).0.blend().and_then(|blend| blend.to());
        to.map(|clip| (clip.clip_index, clip.time))
    }

    fn begin(&mut self, at: f64, action: FittedAction, total_ms: u32) {
        self.track
            .push(at, ActionFact::Begin(from_tick(at, action, total_ms)));
    }

    fn end(&mut self, at: f64) {
        self.track.push(at, ActionFact::End);
    }

    fn shoot(&mut self, at: f64) {
        self.track.push(at, ActionFact::Shot);
    }
}

fn find<'a>(
    entries: &'a [((WeaponKey, Action), TestEntry)],
    weapon: WeaponKey,
    action: Action,
) -> Option<ActionEntry<'a>> {
    let (_, entry) = entries.iter().find(|(key, _)| *key == (weapon, action))?;
    Some(ActionEntry {
        clip_index: entry.clip_index,
        length: entry.length,
        crossfade_ms: entry.crossfade_ms,
        events: &entry.events,
    })
}

/// The authored key of what a weapon's own `clips` shows.
fn key_of(plays: Plays) -> &'static str {
    let entry = plays.weapon_clip().expect("no strike plays here");
    entry.key()
}

fn from_tick(start: f64, action: FittedAction, total_ms: u32) -> FittedBegin {
    FittedBegin {
        action,
        start,
        total_ms,
        lead_ms: 0.0,
        arrival: Arrival::PaysPassed,
    }
}

#[track_caller]
fn assert_shows(shown: Option<(usize, f32)>, action: Action, time: f32) {
    let (clip, at) = shown.expect("a clip shows");
    assert_eq!(clip, clip_of(RIFLE, action), "not {action:?}");
    assert!(
        (at - time).abs() < EPSILON,
        "{action:?} at {at} s, not {time}"
    );
}

#[test]
fn a_finished_action_pays_its_events_first() {
    // Whole ticks, a part of one more, and an end a tick early, as a state that
    // counts its first tick has.
    for (total_ms, ticks) in [(100, 10.0), (105, 11.0), (100, 9.0)] {
        for frames in [vec![], vec![3.0], vec![1.5, 4.5, 8.5]] {
            let mut rig = Rig::body().without(&[Action::Idle]);
            let mut fired = Vec::new();
            rig.begin(1.0, FittedAction::Reload, total_ms);
            rig.end(1.0 + ticks);
            rig.begin(1.0 + ticks, FittedAction::PutAway, 200);
            for now in frames {
                fired.extend(rig.fired_by(now));
            }
            fired.extend(rig.fired_by(1.5 + ticks));
            let expected = [
                "reload.start",
                "reload.middle",
                "reload.end",
                "putAway.start",
            ];
            assert_eq!(fired, expected, "{total_ms} ms over {ticks} ticks");
        }
    }
}

/// Shells shorter than a frame, each carrying a fraction into the next, are all paid
/// in the one evaluation that covers them.
#[test]
fn every_shell_boundary_inside_one_frame_is_paid_in_order() {
    let mut rig = Rig::body().without(&[Action::Idle]);
    let mut started = 1.0;
    for (ticks, lead_ms) in [(3.0, 0.0), (4.0, 5.0), (3.0, 0.0)] {
        let shell = FittedBegin {
            lead_ms,
            ..from_tick(started, FittedAction::Reload, 35)
        };
        rig.track.push(started, ActionFact::Begin(shell));
        started += ticks;
        rig.end(started);
    }
    let shell = ["reload.start", "reload.middle", "reload.end"];
    assert_eq!(rig.fired_by(started), [shell, shell, shell].concat());
    assert_eq!(rig.fired_by(started + 5.0), [""; 0]);
}

#[test]
fn a_cut_action_fires_nothing_later() {
    for frames in [vec![], vec![4.5], vec![2.5, 6.0]] {
        let mut rig = Rig::body().without(&[Action::Idle]);
        rig.begin(1.0, FittedAction::Reload, 100);
        // Past the middle, and three ticks short of the end.
        rig.end(8.0);
        rig.shoot(8.0);
        let mut fired = Vec::new();
        for now in frames {
            fired.extend(rig.fired_by(now));
        }
        fired.extend(rig.fired_by(30.0));
        assert_eq!(fired, ["reload.start", "reload.middle", "fire.start"]);
    }
}

#[test]
fn fitted_actions_cut_fire_and_fire_cuts_idle() {
    let mut rig = Rig::body();
    assert_shows(rig.shown(20.5), Action::Idle, 0.205);
    rig.shoot(30.0);
    assert_shows(rig.shown(35.0), Action::Fire, 0.05);
    // Restarted by the next shot.
    rig.shoot(40.0);
    assert_shows(rig.shown(41.0), Action::Fire, 0.01);
    rig.begin(50.0, FittedAction::Reload, 400);
    assert_shows(rig.shown(60.0), Action::Reload, 0.25);
    // A fitted action ignores a shot, and gives way to the next fitted one.
    rig.shoot(65.0);
    assert_shows(rig.shown(66.0), Action::Reload, 0.4);
    rig.begin(70.0, FittedAction::PutAway, 200);
    assert_shows(rig.shown(80.0), Action::PutAway, 0.5);
    rig.end(90.0);
    assert_shows(rig.shown(95.0), Action::Idle, 0.05);
}

/// `fire` runs its own length at its own rate, then `idle` starts on the instant it
/// was over, and loops.
#[test]
fn fire_plays_once_and_idle_loops_after_it() {
    let mut rig = Rig::body();
    rig.entry(RIFLE, Action::Fire).length = 0.255;
    rig.shoot(10.0);
    assert_shows(rig.shown(35.0), Action::Fire, 0.25);
    assert_shows(rig.shown(40.0), Action::Idle, 0.045);
    assert_shows(rig.shown(145.5), Action::Idle, 0.1);
}

#[test]
fn a_shot_and_a_fitted_action_on_one_tick_show_the_fitted_one() {
    let mut rig = Rig::body();
    assert_eq!(rig.fired_by(4.0), ["idle.start"]);
    rig.shoot(5.0);
    rig.begin(5.0, FittedAction::PutAway, 100);
    let (layer, fired) = rig.at(5.0);
    let clip = layer.blend().unwrap().to().unwrap();
    assert_eq!(clip.clip_index, clip_of(RIFLE, Action::PutAway));
    assert_eq!(fired, ["putAway.start"], "the shot never showed");
}

// Regression: a client's own body played no `fire` for a charged shot, since news that
// the charge ended trails the shot it predicts.
#[test]
fn a_shot_ends_a_charge() {
    let mut rig = Rig::body();
    let charge = ChargeRef {
        action: ActivationAction::Primary,
        mode: None,
    };
    let held = FittedAction::Charge(HeldCharge {
        charge,
        quick: None,
    });
    rig.begin(10.0, held, 400);
    rig.shoot(20.0);
    assert_shows(rig.shown(21.0), Action::Fire, 0.01);
    rig.end(26.0);
    assert_shows(rig.shown(27.0), Action::Fire, 0.07);
}

#[test]
fn a_missing_entry_falls_to_idle_and_then_to_rest() {
    let act = |rig: &mut Rig| {
        rig.begin(10.0, FittedAction::Reload, 100);
        let reload = rig.shown(15.0);
        rig.end(20.0);
        rig.shoot(30.0);
        [reload, rig.shown(35.0)]
    };
    let unauthored = [Action::Reload, Action::Fire];
    let mut idle_only = Rig::body().without(&unauthored);
    let [reload, fire] = act(&mut idle_only);
    assert_shows(reload, Action::Idle, 0.15);
    assert_shows(fire, Action::Idle, 0.35);

    let mut bare = Rig::body().without(&unauthored).without(&[Action::Idle]);
    assert_eq!(act(&mut bare), [None, None]);

    // A shot it has no clip for still cannot outlast the reload that cut it.
    let mut reload_only = Rig::body().without(&[Action::Fire, Action::Idle]);
    let [reload, fire] = act(&mut reload_only);
    assert_shows(reload, Action::Reload, 0.5);
    assert_eq!(fire, None);
}

#[test]
fn an_action_of_no_duration_shows_and_fires_nothing() {
    let mut rig = Rig::body();
    rig.at(4.0);
    rig.begin(5.0, FittedAction::PutAway, 0);
    assert_shows(rig.shown(5.5), Action::Idle, 0.055);
    rig.track.push(6.0, ActionFact::Weapon(Some(SHOTGUN), None));
    rig.begin(6.0, FittedAction::Draw, 0);
    rig.end(7.0);
    let (layer, fired) = rig.at(8.0);
    let clip = layer.blend().unwrap().to().unwrap();
    assert_eq!(clip.clip_index, clip_of(SHOTGUN, Action::Idle));
    assert_eq!(fired, ["idle.start"], "the new weapon's own idle");
}

/// The blend and the pose it leaves, `at` ticks in.
fn blend(rig: &mut Rig, now: f64) -> ActionBlend {
    rig.at(now).0.blend().expect("the layer draws")
}

#[track_caller]
fn assert_weight(blend: ActionBlend, weight: f32) {
    let drawn = blend.weight();
    assert!((drawn - weight).abs() < EPSILON, "{drawn}, not {weight}");
}

#[track_caller]
fn assert_leaves(blend: ActionBlend, action: Action, time: f32) {
    let ActionFrom::Clip(clip) = blend.from() else {
        panic!("leaves {:?}", blend.from());
    };
    assert_shows(Some((clip.clip_index, clip.time)), action, time);
}

#[test]
fn action_fades_follow_the_incoming_entry() {
    let mut rig = Rig::body();
    rig.entry(RIFLE, Action::Idle).crossfade_ms = 200.0;
    rig.entry(RIFLE, Action::Fire).crossfade_ms = 50.0;
    rig.entry(RIFLE, Action::Reload).crossfade_ms = 100.0;
    // The first frame drawn has nothing to fade out of.
    assert_weight(blend(&mut rig, 5.0), 1.0);

    rig.begin(10.0, FittedAction::Reload, 400);
    let entering = blend(&mut rig, 12.5);
    assert_weight(entering, 0.25);
    assert_leaves(entering, Action::Idle, 0.1);
    assert_weight(blend(&mut rig, 20.0), 1.0);

    // Out of the pose it ended in, though no frame fell on it.
    rig.end(50.0);
    let resting = blend(&mut rig, 55.0);
    assert_weight(resting, 0.25);
    assert_leaves(resting, Action::Reload, 1.0);

    rig.shoot(100.0);
    rig.at(100.0);
    let firing = blend(&mut rig, 102.0);
    assert_weight(firing, 0.4);
    // The same shot again fades over the same entry.
    rig.shoot(110.0);
    let again = blend(&mut rig, 111.0);
    assert_weight(again, 0.2);
    assert_leaves(again, Action::Fire, 0.1);

    // No fade cuts.
    rig.entry(RIFLE, Action::PutAway).crossfade_ms = 0.0;
    rig.begin(120.0, FittedAction::PutAway, 100);
    let cut = blend(&mut rig, 120.0);
    assert_weight(cut, 1.0);
    assert_eq!(cut.from(), ActionFrom::Base);
}

#[test]
fn an_action_with_none_after_it_fades_out_over_its_own() {
    let mut rig = Rig::body().without(&[Action::Idle]);
    rig.entry(RIFLE, Action::Reload).crossfade_ms = 100.0;
    assert_eq!(rig.shown(0.0), None);
    rig.begin(10.0, FittedAction::Reload, 400);
    assert_eq!(blend(&mut rig, 12.0).from(), ActionFrom::Base);
    rig.at(30.0);
    rig.end(50.0);
    let leaving = blend(&mut rig, 57.0);
    assert_weight(leaving, 0.7);
    assert_eq!(leaving.to(), None);
    assert_leaves(leaving, Action::Reload, 1.0);
    assert_eq!(rig.at(60.0).0.blend(), None);
}

#[test]
fn a_fade_is_no_longer_than_the_action_it_brings() {
    let mut rig = Rig::body();
    rig.entry(RIFLE, Action::Draw).crossfade_ms = 300.0;
    rig.entry(RIFLE, Action::Fire).crossfade_ms = 300.0;
    rig.entry(RIFLE, Action::Fire).length = 0.1;
    rig.at(5.0);
    rig.begin(10.0, FittedAction::Draw, 80);
    assert_weight(blend(&mut rig, 14.0), 0.5);
    rig.end(18.0);
    rig.at(19.0);
    rig.shoot(20.0);
    assert_weight(blend(&mut rig, 25.0), 0.5);
}

#[test]
fn a_change_mid_fade_goes_on_from_the_drawn_blend() {
    let mut rig = Rig::body();
    for action in Action::ALL {
        rig.entry(RIFLE, action).crossfade_ms = 100.0;
    }
    rig.at(5.0);
    rig.shoot(10.0);
    let cut = blend(&mut rig, 14.0);
    let mut tags = Vec::new();
    let mut previous = cut;
    for shot in [15.0, 20.0] {
        rig.shoot(shot);
        for now in [shot + 1.0, shot + 4.0] {
            let layer = rig.at(now).0;
            let interrupt = layer.interrupt().expect("a fade cut a fade");
            assert_eq!(interrupt.previous, previous, "held for the whole fade");
            tags.push(interrupt.tag);
            assert_weight(layer.blend().unwrap(), (now - shot) as f32 / 10.0);
        }
        previous = blend(&mut rig, shot + 4.5);
    }
    assert_eq!(tags[0], tags[1]);
    assert_eq!(tags[2], tags[3]);
    assert_ne!(tags[0], tags[2], "each cut is a pose of its own");
    assert_eq!(rig.at(30.0).0.interrupt(), None, "the last fade ended");

    // Nor does a reset hand an old pose's tag out again.
    rig.track.reset();
    rig.track.push(0.0, ActionFact::Weapon(Some(RIFLE), None));
    rig.at(1.0);
    rig.shoot(2.0);
    rig.at(3.0);
    rig.shoot(4.0);
    let tag = rig.at(5.0).0.interrupt().expect("cut again").tag;
    assert!(!tags.contains(&tag));
}

#[test]
fn a_body_fades_into_a_new_weapon_and_the_view_does_not() {
    for (policy, fades) in [
        (FadePolicy::EveryChange, true),
        (FadePolicy::WithinOneWeapon, false),
    ] {
        // Two of one archetype are still two weapons.
        for next in [SHOTGUN, RIFLE] {
            let mut rig = Rig::new(policy);
            for weapon in [RIFLE, SHOTGUN] {
                rig.entry(weapon, Action::Draw).crossfade_ms = 100.0;
                rig.entry(weapon, Action::Reload).crossfade_ms = 100.0;
            }
            rig.at(5.0);
            // Within the weapon both fade; the other weapon then cuts that fade.
            rig.begin(10.0, FittedAction::Reload, 300);
            assert!(blend(&mut rig, 12.0).weight() < 1.0, "{policy:?}");
            rig.end(15.0);
            rig.track.push(15.0, ActionFact::Weapon(Some(next), None));
            rig.begin(15.0, FittedAction::Draw, 300);
            let layer = rig.at(16.0).0;
            let drawn = layer.blend().unwrap();
            assert_eq!(drawn.to().unwrap().clip_index, clip_of(next, Action::Draw));
            assert_eq!(drawn.weight() < 1.0, fades, "{policy:?}");
            assert_eq!(layer.interrupt().is_some(), fades, "{policy:?}");
        }
    }
}

/// A body's weapon can go while its fade runs; the view has nothing left to fade.
#[test]
fn a_weapon_that_leaves_the_hand_fades_off_a_body_alone() {
    for (policy, fades) in [
        (FadePolicy::EveryChange, true),
        (FadePolicy::WithinOneWeapon, false),
    ] {
        let mut rig = Rig::new(policy);
        rig.entry(RIFLE, Action::Idle).crossfade_ms = 100.0;
        rig.at(5.0);
        rig.track.push(10.0, ActionFact::Weapon(None, None));
        let layer = rig.at(12.0).0;
        assert_eq!(layer.blend().is_some(), fades, "{policy:?}");
        assert_eq!(rig.shown(30.0), None);
    }
}

#[test]
fn an_action_under_way_pays_what_it_passed_or_skips_it() {
    for (arrival, expected) in [
        (Arrival::PaysPassed, vec!["reload.start", "reload.middle"]),
        (Arrival::SkipsPassed, vec![]),
    ] {
        let mut rig = Rig::body().without(&[Action::Idle]);
        rig.at(0.0);
        let begin = FittedBegin {
            arrival,
            ..from_tick(10.0, FittedAction::Reload, 200)
        };
        rig.track.push(22.0, ActionFact::Begin(begin));
        assert_shows(rig.shown(22.0), Action::Reload, 0.6);
        rig.track.reset();

        rig.track.push(21.0, ActionFact::Weapon(Some(RIFLE), None));
        rig.track.push(22.0, ActionFact::Begin(begin));
        let (layer, fired) = rig.at(22.0);
        assert_weight(layer.blend().unwrap(), 1.0);
        assert_eq!(fired, expected, "{arrival:?}");
        assert_eq!(rig.fired_by(29.0), [""; 0]);
        rig.end(30.0);
        assert_eq!(rig.fired_by(31.0), ["reload.end"], "still ahead");
    }
}

/// A cut that is taken back shows the action it cut where that has got to since, and
/// fires only what is still ahead of it.
#[test]
fn an_uncovered_action_goes_on_at_its_current_phase() {
    let mut rig = Rig::body();
    rig.entry(RIFLE, Action::Reload).crossfade_ms = 100.0;
    let reload = from_tick(10.0, FittedAction::Reload, 400);
    rig.track.push(10.0, ActionFact::Begin(reload));
    assert_eq!(rig.fired_by(20.0), ["idle.start", "reload.start"]);
    rig.begin(22.0, FittedAction::PutAway, 200);
    assert_eq!(rig.fired_by(31.0), ["putAway.start"]);

    let uncovered = FittedBegin {
        arrival: Arrival::SkipsPassed,
        ..reload
    };
    rig.track.push(31.5, ActionFact::Begin(uncovered));
    let (layer, fired) = rig.at(33.5);
    assert_eq!(fired, [""; 0], "its middle went by under the cut");
    let blend = layer.blend().unwrap();
    assert_weight(blend, 0.2);
    let to = blend.to().unwrap();
    assert_shows(Some((to.clip_index, to.time)), Action::Reload, 0.5875);
    rig.end(50.0);
    assert_eq!(rig.fired_by(50.0), ["reload.end", "idle.start"]);
}

/// News of a whole action can come after the time it covers.
#[test]
fn facts_older_than_the_last_evaluation_still_pay_in_order() {
    let mut rig = Rig::body().without(&[Action::Idle]);
    rig.at(40.0);
    rig.begin(10.0, FittedAction::Reload, 100);
    rig.end(20.0);
    rig.begin(20.0, FittedAction::PutAway, 100);
    rig.end(26.0);
    rig.shoot(38.0);
    let (layer, fired) = rig.at(41.0);
    let reload = ["reload.start", "reload.middle", "reload.end"];
    let cut = ["putAway.start", "putAway.middle", "fire.start"];
    assert_eq!(fired, [reload, cut].concat());
    let shown = layer.blend().unwrap().to().unwrap();
    assert_shows(Some((shown.clip_index, shown.time)), Action::Fire, 0.03);
}

/// The frames since a change really came drew the old clip going on, so the fade out of it
/// leaves from the last of them.
#[test]
fn a_change_told_late_leaves_from_the_pose_last_drawn() {
    let fading = || {
        let mut rig = Rig::body();
        for action in Action::ALL {
            rig.entry(RIFLE, action).crossfade_ms = 100.0;
        }
        rig
    };
    let mut idling = fading();
    idling.at(40.0);
    idling.begin(35.0, FittedAction::Reload, 400);
    let mut firing = fading();
    firing.shoot(0.0);
    firing.at(40.0);
    firing.begin(35.0, FittedAction::Reload, 400);
    let mut reloading = fading();
    reloading.begin(0.0, FittedAction::Reload, 800);
    reloading.at(40.0);
    reloading.end(35.0);
    let mut told_when = fading();
    told_when.begin(0.0, FittedAction::Reload, 800);
    told_when.at(40.0);
    told_when.track.push(40.5, ActionFact::EndedAt(35.0));
    for (rig, action, time) in [
        (&mut idling, Action::Idle, 0.4),
        (&mut firing, Action::Fire, 0.4),
        (&mut reloading, Action::Reload, 0.5),
        (&mut told_when, Action::Reload, 0.5),
    ] {
        let leaving = blend(rig, 41.0);
        assert_leaves(leaving, action, time);
        assert!(leaving.weight() <= 0.1 + EPSILON, "begun by the last frame");
    }

    // Out of a fade under way, it leaves from that fade as it was drawn.
    let mut rig = fading();
    rig.at(5.0);
    rig.shoot(10.0);
    let drawn = blend(&mut rig, 14.0);
    rig.begin(12.0, FittedAction::Reload, 400);
    let layer = rig.at(15.0).0;
    let interrupt = layer.interrupt().expect("a fade cut a fade");
    assert_eq!(interrupt.previous, drawn);
    assert_weight(layer.blend().unwrap(), 0.1);

    // A clock that stepped back drew the earlier time last.
    let mut rig = fading();
    rig.at(40.0);
    rig.at(30.0);
    rig.begin(35.0, FittedAction::Reload, 400);
    assert_leaves(blend(&mut rig, 36.0), Action::Idle, 0.35);
}

#[test]
fn a_fact_ahead_of_the_evaluated_time_waits_for_it() {
    let mut rig = Rig::body();
    rig.shoot(12.0);
    rig.begin(10.0, FittedAction::Reload, 100);
    assert_shows(rig.shown(9.5), Action::Idle, 0.095);
    assert_shows(rig.shown(10.5), Action::Reload, 0.05);
    rig.end(11.0);
    assert_shows(rig.shown(11.5), Action::Idle, 0.005);
    assert_shows(rig.shown(12.5), Action::Fire, 0.005);
}

#[test]
fn a_clock_that_steps_back_moves_the_clip_and_fires_nothing_twice() {
    let mut rig = Rig::body().without(&[Action::Idle]);
    rig.begin(10.0, FittedAction::Reload, 200);
    assert_eq!(rig.fired_by(20.5), ["reload.start", "reload.middle"]);
    let (layer, fired) = rig.at(16.0);
    let clip = layer.blend().unwrap().to().unwrap();
    assert_shows(Some((clip.clip_index, clip.time)), Action::Reload, 0.3);
    assert_eq!(fired, [""; 0]);
    assert_eq!(rig.fired_by(21.0), [""; 0]);
}

/// Drawn first in news of a later tick, a body keeps what that tick passed to itself,
/// and shows no action the clock has gone back to before.
#[test]
fn a_clock_behind_the_first_news_waits_for_the_start_and_repeats_nothing() {
    let mut rig = Rig::body();
    let joined = FittedBegin {
        arrival: Arrival::SkipsThrough(22.0),
        ..from_tick(18.0, FittedAction::Reload, 200)
    };
    rig.track.push(0.0, ActionFact::Begin(joined));
    assert_shows(rig.shown(22.0), Action::Reload, 0.2);
    assert_shows(rig.shown(16.0), Action::Idle, 0.0);
    assert_shows(rig.shown(17.0), Action::Idle, 0.01);
    let (layer, fired) = rig.at(19.0);
    let clip = layer.blend().unwrap().to().unwrap();
    assert_shows(Some((clip.clip_index, clip.time)), Action::Reload, 0.05);
    assert_eq!(fired, [""; 0], "it began before the news");
    assert_eq!(rig.fired_by(29.0), ["reload.middle"]);
}

#[test]
fn a_timer_that_stood_still_moves_the_rest_of_its_action_later() {
    let mut rig = Rig::body().without(&[Action::Idle]);
    rig.begin(10.0, FittedAction::Reload, 200);
    assert_eq!(rig.fired_by(20.0), ["reload.start", "reload.middle"]);
    rig.track.push(21.0, ActionFact::Paused(4.0));
    let (layer, fired) = rig.at(22.0);
    let clip = layer.blend().unwrap().to().unwrap();
    assert_shows(Some((clip.clip_index, clip.time)), Action::Reload, 0.4);
    assert_eq!(fired, [""; 0]);
    assert_eq!(rig.fired_by(25.0), [""; 0], "the middle has sounded");
    rig.end(34.0);
    assert_eq!(rig.fired_by(34.0), ["reload.end"]);
}

/// A shot can present ahead of the tick it was fired on, and so ahead of the end of
/// the action it follows; or long after.
#[test]
fn an_end_told_out_of_its_time_is_judged_by_its_own_tick() {
    for (ended, told, expected) in [
        (30.0, 24.0, vec!["reload.end"]),
        (26.0, 21.0, vec![]),
        (16.0, 24.0, vec![]),
    ] {
        let mut rig = Rig::body().without(&[Action::Idle]);
        rig.begin(10.0, FittedAction::Reload, 200);
        let passed = ["reload.start", "reload.middle"];
        assert_eq!(rig.fired_by(20.5), passed);
        rig.track.push(told, ActionFact::EndedAt(ended));
        assert_eq!(rig.fired_by(told + 20.0), expected, "ended on {ended}");
    }
}

#[test]
fn a_replaced_clip_goes_on_at_the_same_progress() {
    let replace = |rig: &mut Rig, action| {
        let entry = rig.entry(RIFLE, action);
        entry.clip_index = 99;
        entry.length = 2.0;
        // One mark behind where it now is, and one ahead.
        entry.events[0].time = 0.02;
        entry.events[1].time = 1.9;
        entry.events[2].time = 2.0;
    };

    // A fitted action keeps its share of the clip.
    let mut rig = Rig::body();
    rig.begin(10.0, FittedAction::Reload, 200);
    rig.at(15.0);
    replace(&mut rig, Action::Reload);
    let (layer, fired) = rig.at(20.0);
    let clip = layer.blend().unwrap().to().unwrap();
    assert_eq!((clip.clip_index, clip.time), (99, 1.0));
    assert_eq!(fired, [""; 0]);
    assert_eq!(rig.fired_by(29.5), ["reload.middle"]);

    // The others keep their elapsed time.
    for action in [Action::Fire, Action::Idle] {
        let mut rig = Rig::body();
        if action == Action::Fire {
            rig.shoot(0.0);
        }
        rig.at(5.0);
        replace(&mut rig, action);
        let (layer, fired) = rig.at(20.0);
        let clip = layer.blend().unwrap().to().unwrap();
        assert_eq!(clip.clip_index, 99);
        assert!(
            (clip.time - 0.2).abs() < EPSILON,
            "{action:?} {}",
            clip.time
        );
        assert_eq!(fired, [""; 0], "{action:?}");
    }
}

#[test]
fn an_entry_removed_mid_action_ends_it_at_once() {
    for action in [Action::Reload, Action::Fire] {
        let mut rig = Rig::body();
        match action {
            Action::Reload => rig.begin(10.0, FittedAction::Reload, 200),
            _ => rig.shoot(10.0),
        }
        rig.at(18.0);
        let mut rig = rig.without(&[action]);
        let (layer, fired) = rig.at(20.0);
        let clip = layer.blend().unwrap().to().unwrap();
        assert_shows(Some((clip.clip_index, clip.time)), Action::Idle, 0.02);
        assert_eq!(fired, ["idle.start"], "{action:?} owes nothing");
    }
    let mut rig = Rig::body();
    rig.at(18.0);
    let mut rig = rig.without(&[Action::Idle]);
    assert_eq!(rig.shown(20.0), None);
}

#[test]
fn a_reset_forgets_everything_and_owes_nothing() {
    let mut rig = Rig::body();
    rig.entry(RIFLE, Action::Draw).crossfade_ms = 100.0;
    rig.begin(10.0, FittedAction::Reload, 100);
    rig.at(12.0);
    rig.end(20.0);
    rig.shoot(25.0);
    rig.track.reset();
    let (layer, fired) = rig.at(30.0);
    assert_eq!(layer.blend(), None);
    assert_eq!(fired, [""; 0]);

    rig.track.reset();
    rig.track.push(1.0, ActionFact::Weapon(Some(SHOTGUN), None));
    rig.begin(1.0, FittedAction::Draw, 200);
    assert_weight(blend(&mut rig, 2.0), 1.0);
}

/// One step of a weapon's life: what happens, and how many ticks later.
#[derive(Debug, Clone)]
enum Step {
    Begin(FittedAction, u32, f64, Arrival),
    End,
    Shot,
    Weapon(Option<WeaponKey>),
}

fn step() -> impl Strategy<Value = (Step, u32)> {
    let action = prop::sample::select(vec![
        FittedAction::PutAway,
        FittedAction::Draw,
        FittedAction::Reload,
    ]);
    let arrival = prop::sample::select(vec![Arrival::PaysPassed, Arrival::SkipsPassed]);
    let begin = (action, 0u32..300, -10.0f64..10.0, arrival)
        .prop_map(|(action, total, lead, arrival)| Step::Begin(action, total, lead, arrival));
    let weapon = prop::sample::select(vec![None, Some(RIFLE), Some(SHOTGUN)]);
    let step = prop_oneof![
        3 => begin,
        2 => Just(Step::End),
        2 => Just(Step::Shot),
        1 => weapon.prop_map(Step::Weapon),
    ];
    (step, 0u32..40)
}

proptest! {
    /// Which events a body fires follows from what its weapon did, so one drawn every
    /// frame, one drawn once and one nobody drew sound alike.
    #[test]
    fn body_events_do_not_depend_on_the_body_being_sampled(
        steps in prop::collection::vec(step(), 1..12),
        frame in 0.2f64..30.0,
    ) {
        let play = |frame: Option<f64>| {
            let mut rig = Rig::body();
            let mut tick = 1u32;
            let mut now = 0.0;
            let mut fired = Vec::new();
            for (step, later) in &steps {
                let at = f64::from(tick);
                rig.track.push(at, match *step {
                    Step::Begin(action, total_ms, lead_ms, arrival) => {
                        ActionFact::Begin(FittedBegin {
                            lead_ms,
                            arrival,
                            ..from_tick(at, action, total_ms)
                        })
                    }
                    Step::End => ActionFact::End,
                    Step::Shot => ActionFact::Shot,
                    Step::Weapon(weapon) => ActionFact::Weapon(weapon, None),
                });
                tick += later;
                while let Some(frame) = frame.filter(|frame| now + frame < f64::from(tick)) {
                    now += frame;
                    fired.extend(rig.fired_by(now));
                }
            }
            fired.extend(rig.fired_by(f64::from(tick) + 50.0));
            fired
        };
        prop_assert_eq!(play(Some(frame)), play(None));
    }
}

#[test]
fn a_steady_frame_allocates_nothing() {
    let mut rig = Rig::body();
    for action in Action::ALL {
        rig.entry(RIFLE, action).crossfade_ms = 100.0;
    }
    let mut fired = 0;
    let mut now = 0.0;
    let mut play = |rig: &mut Rig| {
        // A reload, cut by a shot mid-fade, then rest.
        rig.begin(now + 1.0, FittedAction::Reload, 300);
        rig.end(now + 8.0);
        rig.shoot(now + 8.0);
        for _ in 0..240 {
            now += 0.5;
            let entries = &rig.entries;
            rig.track.evaluate(
                now,
                TICK,
                |weapon, plays| find(entries, weapon, plays.weapon_clip()?),
                |_| fired += 1,
            );
        }
    };
    play(&mut rig);
    let probe = AllocSnapshot::arm();
    play(&mut rig);
    assert_eq!(probe.allocs_since(), 0);
    assert!(fired > 6, "{fired}");
}
