// A reload of the mod in the middle of the local pawn's actions, in its view and on its
// body.
// See: context/lib/entity_model.md §Components (Weapon clips) ·
// context/lib/resource_management.md §8.2 (Debug descriptor reload)

use WeaponClipAction as Action;
use postretro_foundation::{ReloadStyle, WeaponClipAction, WeaponClips};

use super::machine_test_fixtures::{
    MARKS, MachineRig, Press, TICK, TICK_MS, fired, mirror_in_view, reloading, state_of, weapon,
};
use crate::viewmodel::motion::ResolvedClips;

/// A rifle three rounds short that reloads in half a second and plays `actions`, alike
/// in the view and on the body.
fn rifle(actions: &[Action]) -> MachineRig {
    let rig = MachineRig::new(vec![weapon("rifle", actions, |weapon| {
        weapon.resource = reloading(ReloadStyle::Magazine, 500);
    })]);
    rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
    rig
}

fn edit_clips(rig: &MachineRig, edit: impl FnOnce(&mut Option<WeaponClips>)) {
    rig.reload_mod(|entities| edit(&mut entities[0].weapon.as_mut().unwrap().clips));
}

/// Have `action` play the clip of `clip`'s, in the view and on the body.
fn rename(rig: &MachineRig, action: Action, clip: Action) {
    edit_clips(rig, |clips| {
        let clips = clips.as_mut().unwrap();
        let (body, view) = match action {
            Action::Idle => (&mut clips.body.idle, &mut clips.view.idle),
            Action::Fire => (&mut clips.body.fire, &mut clips.view.fire),
            Action::Reload => (&mut clips.body.reload, &mut clips.view.reload),
            Action::Draw => (&mut clips.body.draw, &mut clips.view.draw),
            Action::PutAway => (&mut clips.body.put_away, &mut clips.view.put_away),
        };
        body.as_mut().unwrap().state = state_of(clip).to_owned();
        view.as_mut().unwrap().clip = state_of(clip).to_owned();
    });
}

fn marks_of(action: Action) -> Vec<String> {
    let marks = MARKS.iter();
    marks
        .map(|(mark, _)| format!("{}.{mark}", action.key()))
        .collect()
}

#[track_caller]
fn assert_shows(shown: &super::machine_test_fixtures::Shown, clip: Action, time: f32) {
    let (played, at) = shown.action().expect("a clip shows");
    assert_eq!(played, clip);
    assert!((at - time).abs() < 1.0e-3, "{clip:?} at {at} s, not {time}");
}

/// A fitted action keeps its share of the time latched for it, and the other two the
/// time they have played, whatever the new clip's length.
#[test]
fn a_renamed_clip_keeps_its_progress() {
    let mut rig = rifle(&Action::ALL);
    // `fire`'s own clip is half as long as the rest.
    rig.load_models(0.5);
    let mut frames = rig.play(Press::Nothing, 40);
    let idled = 39.5 * TICK;
    assert_shows(frames.last().unwrap(), Action::Idle, idled);
    rename(&rig, Action::Idle, Action::Fire);
    frames.extend(rig.play(Press::Nothing, 1));
    assert_shows(frames.last().unwrap(), Action::Fire, idled + TICK - 0.5);
    rename(&rig, Action::Idle, Action::Idle);
    assert_shows(&rig.frame(0.5), Action::Idle, idled + TICK);

    // A new name every tick, one of them ahead of each frame a mark falls on.
    let mut frames = Vec::new();
    for tick in 0..29_u8 {
        rig.tick(if tick == 0 {
            Press::Reload
        } else {
            Press::Nothing
        });
        let clip = if tick % 2 == 0 {
            Action::Draw
        } else {
            Action::Reload
        };
        rename(&rig, Action::Reload, clip);
        let shown = rig.frame(0.5);
        assert_shows(&shown, clip, (f32::from(tick) + 0.5) * TICK_MS / 500.0);
        frames.push(shown);
    }
    frames.extend(rig.play(Press::Nothing, 2));
    assert_eq!(fired(&frames)[..4], marks_of(Action::Reload));
    assert_shows(frames.last().unwrap(), Action::Idle, 1.5 * TICK);

    rig.play(Press::Fire, 20);
    rename(&rig, Action::Fire, Action::Draw);
    let after = rig.play(Press::Nothing, 39);
    assert_shows(&after[0], Action::Draw, 20.5 * TICK);
    assert_shows(&after[38], Action::Draw, 58.5 * TICK);
    assert_eq!(fired(&after), ["fire.late"], "the one still ahead");
}

/// The shot is over by the new clip, but its last frame was drawn a moment ago.
#[test]
fn a_shorter_fire_clip_ends_where_the_last_frame_left_it() {
    let mut rig = rifle(&[Action::Idle, Action::Fire]);
    rig.load_models(0.2);
    rename(&rig, Action::Fire, Action::Draw);
    rig.tick(Press::Nothing);
    rig.play(Press::Fire, 50);
    rename(&rig, Action::Fire, Action::Fire);
    let after = rig.play(Press::Nothing, 1);
    assert_shows(&after[0], Action::Idle, TICK);
    assert_eq!(
        fired(&after),
        ["idle.start"],
        "not what it would have passed since"
    );
}

#[test]
fn a_removed_entry_returns_the_stand_in() {
    let actions = [Action::Idle, Action::Reload];
    for whole_block in [false, true] {
        let mut rig = rifle(&actions);
        rig.play(Press::Nothing, 1);
        let before = rig.play(Press::Reload, 14);
        assert_eq!(fired(&before)[..2], marks_of(Action::Reload)[..2]);
        let voiced = |rig: &MachineRig| {
            let mut events = rig.weapon_events.iter();
            events.any(|emission| rig.actions.view_voices(emission, |_| true))
        };
        assert!(rig.actions.view_clips().reload);

        let mut taken = None;
        edit_clips(&rig, |clips| {
            taken.clone_from(clips);
            if whole_block {
                *clips = None;
            } else {
                let clips = clips.as_mut().unwrap();
                clips.body.reload = None;
                clips.view.reload = None;
            }
        });
        let after = rig.play(Press::Nothing, 1);
        let resolved = ResolvedClips {
            idle: !whole_block,
            ..ResolvedClips::default()
        };
        assert_eq!(rig.actions.view_clips(), resolved, "the dip is back");
        if whole_block {
            assert_eq!(after[0].blend(), None, "the rest pose and the base layer");
            assert_eq!(after[0].fired, [""; 0]);
        } else {
            assert_shows(&after[0], Action::Idle, TICK);
            assert_eq!(after[0].fired, ["idle.start"]);
        }

        // Back again, it takes up the reload where that has got to.
        rig.play(Press::Nothing, 4);
        edit_clips(&rig, |clips| *clips = taken);
        let back = rig.play(Press::Nothing, 1);
        assert_shows(&back[0], Action::Reload, 19.5 * TICK_MS / 500.0);
        let ahead = rig.play(Press::Nothing, 9);
        assert_eq!(back[0].fired, [""; 0], "what it passed is over");
        assert_eq!(fired(&ahead), marks_of(Action::Reload)[2..3]);

        // Gone as the reload completes: its keys sound that.
        edit_clips(&rig, |clips| *clips = None);
        let mut completed = false;
        for _ in 0..3 {
            rig.play(Press::Nothing, 1);
            completed |= !rig.weapon_events.is_empty();
            assert!(!voiced(&rig));
        }
        assert!(completed, "the reload ended in these ticks");
    }
}

/// An entry the last build lacked, in a weapon that has some and in one with none.
#[test]
fn an_added_entry_shows_the_running_action() {
    for authored in [&[Action::Idle][..], &[]] {
        let mut rig = rifle(authored);
        let had_clips = !authored.is_empty();
        if !had_clips {
            edit_clips(&rig, |clips| *clips = None);
        }
        rig.tick(Press::Nothing);
        let before = rig.play(Press::Reload, 12);
        assert_eq!(before[11].blend().is_some(), had_clips);
        rig.reload_mod(|entities| {
            entities[0].weapon.as_mut().unwrap().clips =
                Some(super::machine_test_fixtures::body_clips(&[Action::Reload]));
            mirror_in_view(&mut entities[0], 0.0);
        });
        let after = rig.play(Press::Nothing, 17);
        for (tick, shown) in after.iter().enumerate() {
            let into = tick as f32 + 12.5;
            assert_shows(shown, Action::Reload, into * TICK_MS / 500.0);
        }
        assert_eq!(fired(&after), ["reload.late"], "the one still ahead");
    }
}

#[test]
fn what_a_mark_does_and_how_a_clip_fades_follow_the_reload() {
    let mut rifle = weapon("rifle", &[Action::Idle, Action::Reload], |weapon| {
        weapon.resource = reloading(ReloadStyle::Magazine, 500);
    });
    mirror_in_view(&mut rifle, 0.0);
    let mut rig = MachineRig::with_views(vec![rifle]);
    rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
    rig.tick(Press::Nothing);
    rig.tick(Press::Reload);
    assert_eq!(rig.view_frame(0.5).blend().unwrap().weight(), 1.0, "a cut");
    rig.tick_for(12);
    rig.view_frame(0.5);
    edit_clips(&rig, |clips| {
        let view = &mut clips.as_mut().unwrap().view;
        let late = view.reload.as_mut().unwrap().events.get_mut("late");
        let late = late.unwrap();
        (late.sound, late.emits) = (Some("clack".to_owned()), Some("seated".to_owned()));
        view.idle.as_mut().unwrap().crossfade_ms = Some(100.0);
    });
    let (mut heard, mut raised) = (Vec::new(), Vec::new());
    let mut weights = Vec::new();
    for _ in 0..24 {
        rig.tick(Press::Nothing);
        let shown = rig.view_frame(0.5);
        weights.push(shown.blend().unwrap().weight());
        heard.extend(shown.fired);
        let emits = rig.actions.view_emits();
        raised.extend(emits.map(|(_, reaction)| reaction.to_owned()));
    }
    assert_eq!(heard[..2], ["clack", "reload.end"]);
    assert_eq!(raised, ["seated"]);
    let fading = weights.iter().filter(|weight| **weight < 1.0);
    assert_eq!(fading.count(), 6, "a tenth of a second into `idle`");

    // One that a reload takes away mid-fade leaves on the pose last drawn.
    rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
    edit_clips(&rig, |clips| {
        let reload = &mut clips.as_mut().unwrap().view.reload;
        reload.as_mut().unwrap().crossfade_ms = Some(200.0);
    });
    rig.tick(Press::Reload);
    rig.tick_for(4);
    let drawn = rig.view_frame(0.5).blend().unwrap();
    assert!(drawn.weight() < 1.0);
    edit_clips(&rig, |clips| clips.as_mut().unwrap().view.reload = None);
    let cut = rig.view_frame(0.5).blend().unwrap();
    assert_eq!(cut.weight(), 0.0, "no step");
    assert_eq!(cut.to().unwrap().clip_index, 1, "on the way to `idle`");
}

/// A body's states come with its mesh, which waits for the next level load.
#[test]
fn a_body_entry_for_a_new_state_plays_after_the_next_level_load() {
    let mut rig = rifle(&[Action::Reload]);
    rig.tick(Press::Nothing);
    rig.play(Press::Reload, 5);
    edit_clips(&rig, |clips| {
        let reload = &mut clips.as_mut().unwrap().body.reload;
        reload.as_mut().unwrap().state = "added".to_owned();
    });
    rig.tick(Press::Nothing);
    rig.present_at(0.5);
    assert_eq!(rig.layer_on(rig.pawn).blend(), None);
    assert!(rig.view().action().is_some(), "the view has no part in it");

    rig.reload_mod(|entities| {
        let states = &mut entities[1].mesh.as_mut().unwrap().animations;
        let added = states[state_of(Action::Reload)].clone();
        states.insert("added".to_owned(), added);
    });
    rig.actions.clear_level();
    rig.tick(Press::Nothing);
    rig.present_at(0.5);
    let playing = rig.layer_on(rig.pawn).blend().unwrap().to().unwrap();
    assert!((playing.time - 6.5 * TICK_MS / 500.0).abs() < 1.0e-3);
}
