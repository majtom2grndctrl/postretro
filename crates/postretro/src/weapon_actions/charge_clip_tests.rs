// A charge the local pawn holds: the clip it draws the weapon back over, in the view and
// on the body, and what ends it.
// See: context/lib/entity_model.md §Components (Weapon clips)

use serde_json::{Value, json};

use super::machine_test_fixtures::Press;
use super::melee_test_fixtures::*;

/// The ticks a full charge takes.
const FULL: u32 = 24;

/// Charges its slash behind the `stab` clip.
fn charged(edit: impl FnOnce(&mut Value)) -> MeleeRig {
    let blade = with(blade(), |blade| {
        without(blade, "modes");
        blade["primary"]["charge"] = json!({
            "minMs": 100, "fullMs": 400,
            "view": { "clip": "stab", "crossfadeMs": 0 },
            "body": { "state": "stab" },
        });
        edit(blade);
    });
    MeleeRig::new(&[("blade", blade), ("rifle", rifle())], None)
}

/// Holds the trigger for `ticks` in all.
fn hold(rig: &mut MeleeRig, ticks: u32) -> Vec<Frame> {
    let mut frames = rig.play(Press::Fire, 1);
    for _ in 1..ticks {
        rig.tick(Press::HoldFire);
        frames.push(rig.frame(0.0));
    }
    frames
}

#[test]
fn a_charge_draws_back_over_the_time_it_takes_and_holds_there() {
    let mut rig = charged(|_| {});
    let frames = hold(&mut rig, FULL + 20);
    for (tick, frame) in frames.iter().enumerate() {
        let ticks = (tick as u32).min(FULL) as f32;
        assert!(
            at_tick(frame.view, "stab", ticks, FULL),
            "{tick}: {frame:?}"
        );
        assert!(
            at_tick(frame.body, "stab", ticks, FULL),
            "{tick}: {frame:?}"
        );
    }
    let strike = rig.play(Press::Release, SLASH + 1);
    assert!(at_tick(strike[0].view, "slash", 0.0, SLASH));
    assert!(at_tick(strike[0].body, "slash", 0.0, SLASH));
    assert_eq!(strike[SLASH as usize].view.unwrap().0, "blade_idle");
}

#[test]
fn a_charge_let_go_too_soon_goes_back_to_the_weapons_pose() {
    let mut rig = charged(|_| {});
    hold(&mut rig, 3);
    let after = rig.play(Press::Release, 2);
    for frame in after {
        assert_eq!(frame.view.unwrap().0, "blade_idle");
        assert_eq!(frame.body.unwrap().0, "blade_idle");
    }
}

#[test]
fn a_switch_drops_the_charge_and_its_clip() {
    let mut rig = charged(|_| {});
    hold(&mut rig, 10);
    let after = rig.play(Press::Select(1), 2);
    assert!(
        after.iter().all(|frame| frame.view.unwrap().0 != "stab"),
        "{after:?}"
    );
    assert_eq!(after[1].model.as_deref(), Some(RIFLE_VIEW));
    assert_eq!(after[1].body.unwrap().0, "rifle_rest");
}

#[test]
fn a_charge_with_no_clip_keeps_the_weapons_pose() {
    let mut rig = charged(|blade| {
        without(&mut blade["primary"]["charge"], "view");
        without(&mut blade["primary"]["charge"], "body");
    });
    for frame in hold(&mut rig, 30) {
        assert_eq!(frame.view.unwrap().0, "blade_idle");
        assert_eq!(frame.body.unwrap().0, "blade_idle");
        assert_eq!(frame.kick, 0.0, "nothing struck yet");
    }
}

// Regression: the charge cut the follow-through of the strike before it short.
#[test]
fn a_charge_with_no_clip_leaves_the_last_swing_to_run_out() {
    let mut rig = charged(|blade| {
        without(&mut blade["primary"]["charge"], "view");
        without(&mut blade["primary"]["charge"], "body");
    });
    hold(&mut rig, FULL);
    let mut frames = rig.play(Press::Release, SLASH_CHAINS);
    frames.extend(hold(&mut rig, 20));
    for (tick, frame) in frames.iter().enumerate() {
        if tick < SLASH as usize {
            assert!(
                at_tick(frame.view, "slash", tick as f32, SLASH),
                "{frame:?}"
            );
            assert!(
                at_tick(frame.body, "slash", tick as f32, SLASH),
                "{frame:?}"
            );
        } else {
            assert_eq!(frame.view.unwrap().0, "blade_idle", "{tick}");
            assert_eq!(frame.body.unwrap().0, "blade_idle", "{tick}");
        }
    }
}

#[test]
fn a_charges_marks_sound_as_its_clip_passes_them() {
    let sounds = |view: Value| {
        let mut rig = charged(|blade| blade["primary"]["charge"]["view"] = view);
        let frames = hold(&mut rig, FULL + 5);
        let sounds: Vec<_> = frames.into_iter().flat_map(|frame| frame.sounds).collect();
        sounds
    };
    let start = json!({ "sound": "creak" });
    let end = json!({ "sound": "ready" });
    let heard = sounds(json!({
        "clip": "stab", "crossfadeMs": 0, "events": { "start": start, "end": end },
    }));
    assert_eq!(heard, ["creak", "ready"]);
}

/// A gun's charge reads the same field.
#[test]
fn a_gun_draws_back_too_and_its_shot_plays_fire() {
    let rifle = with(rifle(), |rifle| {
        rifle["primary"]["charge"] = json!({
            "minMs": 100, "fullMs": 400, "view": { "clip": "chop", "crossfadeMs": 0 },
        });
    });
    let mut rig = MeleeRig::new(&[("rifle", rifle)], None);
    let frames = hold(&mut rig, FULL);
    assert!(at_tick(frames[12].view, "chop", 12.0, FULL));
    assert_eq!(frames[12].body.unwrap().0, "rifle_rest", "it names none");
    let shot = rig.play(Press::Release, 1);
    assert_eq!(shot[0].view.unwrap().0, "rifle_shot");
}
