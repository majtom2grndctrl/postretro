// A quick melee beside the weapon in hand: which models the first-person view draws on
// every frame, in what pose, and how the weapon in hand makes way.
// See: context/lib/entity_model.md §Components (Weapon clips)

use serde_json::json;

use super::machine_test_fixtures::Press;
use super::melee_test_fixtures::*;
use crate::alloc_probe::AllocSnapshot;

/// The stab's swing goes on after its chain opens on tick 6, when the hand is free.
fn chained_knife() -> serde_json::Value {
    with(knife(), |knife| {
        let stab = knife["primary"]["steps"][0].clone();
        knife["primary"]["steps"][0]["window"] = json!({ "startMs": 16, "endMs": 50 });
        knife["primary"]["steps"][0]["chain"] = json!({ "startMs": 100, "endMs": 400 });
        knife["primary"]["steps"] = json!([knife["primary"]["steps"][0], stab]);
    })
}

/// Drawn back over 20 ticks.
fn charged_knife() -> serde_json::Value {
    with(knife(), |knife| {
        knife["primary"]["charge"] = json!({
            "minMs": 100, "fullMs": 333,
            "view": { "clip": "chop", "crossfadeMs": 0 },
            "body": { "state": "chop" },
        });
    })
}

fn knife_frames(frames: &[Frame]) -> usize {
    let out = frames.iter().filter_map(|frame| frame.quick.as_ref());
    out.inspect(|quick| assert_eq!(quick.model, KNIFE_VIEW))
        .count()
}

fn knife_view(frame: &Frame) -> Clip {
    frame.quick.as_ref().and_then(|quick| quick.view)
}

/// The weapon in hand never leaves the view, nor jumps in it.
#[track_caller]
fn assert_hand_eases(frames: &[Frame]) {
    let hand = |frame: &Frame| frame.model.as_deref() == Some(RIFLE_VIEW);
    assert!(frames.iter().all(hand), "{frames:?}");
    for (tick, pair) in frames.windows(2).enumerate() {
        let step = (pair[1].down - pair[0].down).abs();
        assert!(step < 0.35, "tick {tick}: {step} of the way at once");
    }
}

#[test]
fn a_quick_swing_draws_the_quick_weapon_while_the_one_in_hand_goes_down_and_comes_back() {
    let mut rig = MeleeRig::quick(knife());
    rig.tick_for(30);
    let before = rig.frame(0.0);
    assert_eq!((before.quick.clone(), before.down), (None, 0.0));
    let swung = rig.play(Press::Quick, STAB);
    for (tick, frame) in swung.iter().enumerate() {
        assert!(
            at_tick(knife_view(frame), "stab", tick as f32, STAB),
            "{frame:?}"
        );
        assert_eq!(
            frame.view.unwrap().0,
            "rifle_rest",
            "the gun plays no part of it"
        );
        assert!(at_tick(frame.body, "stab", tick as f32, STAB), "{frame:?}");
        assert_eq!(frame.kick, 0.0, "and a stab with a clip kicks nothing");
    }
    let deepest = swung.iter().map(|frame| frame.down).fold(0.0, f32::max);
    assert!(deepest > 0.99, "it goes all the way down: {deepest}");
    let last = rig.frame(1.0);
    assert!(
        at_tick(knife_view(&last), "stab", 1.0, 1),
        "its last frame: {last:?}"
    );
    let after = rig.play(Press::Nothing, 30);
    assert_eq!(knife_frames(&after), 0, "gone on the tick it ends");
    assert!(
        after.iter().all(|frame| frame.down == 0.0),
        "with the gun back up"
    );
    let all: Vec<_> = [vec![before], swung, vec![last], after].concat();
    assert_hand_eases(&all);
}

#[test]
fn each_weapon_is_drawn_in_its_own_placement() {
    let mut rig = MeleeRig::quick(knife());
    rig.play(Press::Quick, 2);
    let [hand, quick] = [rig.rig.weapons[0], rig.rig.weapons[1]];
    let drawn = rig.drawn_weapons();
    assert_eq!(drawn[0].map(|(weapon, _)| weapon), Some(hand));
    assert_eq!(drawn[1], Some((quick, 0.4)));
}

#[test]
fn whatever_the_hand_starts_under_a_quick_swing_brings_it_back() {
    for (press, shows) in [
        (Press::Fire, "rifle_shot"),
        (Press::Reload, "rifle_load"),
        (Press::Select(1), "high"),
    ] {
        let hand = [("rifle", rifle()), ("blade", blade())];
        let mut rig = MeleeRig::new(&hand, Some(("knife", chained_knife())));
        // A round short, so that there is one to load.
        rig.play(Press::Fire, 30);
        let mut frames = rig.play(Press::Quick, 9);
        assert_eq!(knife_frames(&frames), 9);
        assert!(frames[8].down > 0.0);
        frames = rig.play(press, 9);
        assert_eq!(knife_frames(&frames), 0, "{press:?}");
        assert_eq!(frames[0].view.unwrap().0, shows, "{press:?}");
        assert_eq!(frames[8].down, 0.0, "{press:?}");
    }
}

#[test]
fn a_chained_strike_keeps_the_gun_down() {
    let mut rig = MeleeRig::quick(chained_knife());
    let mut frames = rig.play(Press::Quick, 7);
    let down = frames[6].down;
    frames.extend(rig.play(Press::Quick, STAB));
    assert_eq!(knife_frames(&frames), frames.len());
    assert!(down > 0.5, "{down}");
    assert!(
        frames[7..14].iter().all(|frame| frame.down >= down - 0.01),
        "{frames:?}"
    );
    assert!(at_tick(knife_view(&frames[7]), "stab", 0.0, STAB));
    frames.extend(rig.play(Press::Nothing, 1));
    assert_eq!(frames.last().unwrap().down, 0.0);
    assert_hand_eases(&frames);
}

#[test]
fn a_charged_quick_melee_stays_out_drawn_back_until_it_is_let_go() {
    let mut rig = MeleeRig::quick(charged_knife());
    let mut frames = rig.play(Press::Quick, 1);
    for tick in 1..40 {
        rig.tick(Press::Nothing);
        let frame = rig.frame(0.0);
        let drawn_back = (tick as f32 / 20.0).min(1.0);
        let (clip, at) = knife_view(&frame).unwrap();
        assert_eq!(clip, "chop");
        assert!((at - drawn_back).abs() < 0.02, "tick {tick}: {at}");
        assert_eq!(frame.body.unwrap().0, "chop");
        frames.push(frame);
    }
    assert_eq!(frames[39].down, 1.0);
    let strike = rig.play(Press::Release, STAB + 1);
    assert!(at_tick(knife_view(&strike[0]), "stab", 0.0, STAB));
    assert_eq!(strike[STAB as usize].quick, None);
    assert_eq!(strike[STAB as usize].down, 0.0);
    frames.extend(strike);
    assert_hand_eases(&frames);
}

// Regression: the end of the blade's swing put away the knife that was charging by then.
#[test]
fn a_quick_charge_outlasts_the_swing_it_began_under() {
    let mut rig = MeleeRig::new(&[("blade", blade())], Some(("knife", charged_knife())));
    rig.play(Press::Fire, SLASH_CHAINS);
    let mut frames = rig.play(Press::Quick, SLASH);
    assert_eq!(knife_frames(&frames), SLASH as usize);
    assert!(
        frames
            .iter()
            .all(|frame| knife_view(frame).unwrap().0 == "chop")
    );
    frames = rig.play(Press::Release, 1);
    assert_eq!(knife_view(&frames[0]).unwrap().0, "stab");
}

#[test]
fn a_charge_with_no_clip_let_go_too_soon_leaves_the_quick_swing_to_run_out() {
    let knife = with(chained_knife(), |knife| {
        knife["primary"]["charge"] = json!({ "minMs": 100, "fullMs": 333 });
    });
    let mut rig = MeleeRig::quick(knife);
    rig.play(Press::Quick, 8);
    let mut frames = rig.play(Press::Release, 7);
    frames.extend(rig.play(Press::Quick, 1));
    frames.extend(rig.play(Press::Release, STAB));
    let last = frames.iter().rposition(|frame| frame.quick.is_some());
    assert_eq!(last, Some(STAB as usize - 1), "{frames:?}");
    for (tick, frame) in frames[..STAB as usize].iter().enumerate() {
        let stab = at_tick(knife_view(frame), "stab", tick as f32, STAB);
        assert!(stab, "{tick}: {frame:?}");
    }
    assert_hand_eases(&frames);
}

// Regression: the blade played on beside the knife, and held the slash's last frame.
#[test]
fn a_quick_swing_cuts_the_swing_that_a_dropped_charge_left_playing() {
    let blade = with(blade(), |blade| {
        without(blade, "modes");
        blade["primary"]["charge"] = json!({ "minMs": 100, "fullMs": 400 });
    });
    let mut rig = MeleeRig::new(&[("blade", blade)], Some(("knife", knife())));
    rig.play(Press::Fire, 8);
    rig.play(Press::Release, SLASH_CHAINS);
    rig.play(Press::Fire, 1);
    let dropped = rig.play(Press::Release, 1);
    assert_eq!(dropped[0].view.unwrap().0, "slash", "fixture");
    let frames = rig.play(Press::Quick, STAB);
    for frame in &frames {
        assert_eq!(knife_view(frame).unwrap().0, "stab");
        assert_eq!(frame.view.unwrap().0, "blade_idle");
    }
}

#[test]
fn a_charge_let_go_too_soon_puts_the_quick_weapon_away() {
    let mut rig = MeleeRig::quick(charged_knife());
    rig.play(Press::Quick, 1);
    rig.tick(Press::Nothing);
    assert!(rig.frame(0.0).quick.is_some());
    let after = rig.play(Press::Release, 9);
    assert_eq!(knife_frames(&after), 0);
    assert_eq!(after[0].body.unwrap().0, "rifle_rest");
    assert_eq!(after[8].down, 0.0);
}

/// The rifle's own model, struck another way.
#[test]
fn a_quick_weapon_on_the_model_in_hand_plays_its_clips_there() {
    let butt = with(knife(), |butt| butt["viewmodel"] = json!(RIFLE_VIEW));
    let mut rig = MeleeRig::quick(butt);
    rig.tick_for(30);
    rig.frame(0.0);
    let frames = rig.play(Press::Quick, STAB);
    for (tick, frame) in frames.iter().enumerate() {
        assert_eq!((frame.quick.clone(), frame.down), (None, 0.0));
        assert!(at_tick(frame.view, "stab", tick as f32, STAB), "{frame:?}");
    }
    let after = rig.play(Press::Nothing, 1);
    assert_eq!(after[0].view.unwrap().0, "rifle_rest");
}

#[test]
fn a_shot_cuts_a_butt_short() {
    let butt = with(chained_knife(), |butt| {
        butt["viewmodel"] = json!(RIFLE_VIEW);
    });
    let mut rig = MeleeRig::quick(butt);
    rig.play(Press::Quick, 9);
    let frames = rig.play(Press::Fire, 1);
    assert_eq!(frames[0].view.unwrap().0, "rifle_shot");
}

#[test]
fn a_quick_weapon_with_no_viewmodel_leaves_the_hand_up_and_kicks_it() {
    let bare = with(knife(), |knife| without(knife, "viewmodel"));
    let rifle = with(rifle(), |rifle| {
        without(&mut rifle["viewmodelMotion"], "quickMelee");
    });
    let mut rig = MeleeRig::new(&[("rifle", rifle)], Some(("knife", bare)));
    rig.tick_for(30);
    rig.frame(0.0);
    let frames = rig.play(Press::Quick, STAB + 4);
    assert_eq!(knife_frames(&frames), 0);
    assert!(frames.iter().all(|frame| frame.down == 0.0));
    assert!((frames[0].kick - 0.05).abs() < 1.0e-4, "{:?}", frames[0]);
    assert!(frames.windows(2).all(|pair| pair[1].kick < pair[0].kick));
    let shown = frames.iter().map(|frame| frame.body.unwrap().0);
    let stabs = shown.filter(|clip| *clip == "stab").count();
    assert_eq!(stabs, STAB as usize, "its body clip plays all the same");
}

/// The rifle here names a pose of its own for it. A blow with a clip in the rifle's model
/// needs none.
#[test]
fn a_weapon_with_its_own_pose_swings_into_it_when_nothing_else_shows_the_blow() {
    let mut on_the_rifle = with(knife(), |knife| knife["viewmodel"] = json!(RIFLE_VIEW));
    without(&mut on_the_rifle["primary"]["steps"][0], "view");
    for unseen in [
        with(knife(), |knife| without(knife, "viewmodel")),
        on_the_rifle,
    ] {
        let mut rig = MeleeRig::quick(unseen);
        rig.tick_for(30);
        let mut frames = vec![rig.frame(0.0)];
        frames.extend(rig.play(Press::Quick, STAB + 1));
        assert_eq!(knife_frames(&frames), 0);
        assert!(frames.iter().any(|frame| frame.down > 0.99), "{frames:?}");
        assert!(frames.iter().all(|frame| frame.kick == 0.0));
        assert_eq!(frames.last().unwrap().down, 0.0);
        assert_hand_eases(&frames);
    }
}

/// One with a viewmodel and no clip for the strike is still drawn for as long, and
/// kicks instead of the weapon in hand.
#[test]
fn a_quick_swing_with_no_clip_rests_in_the_quick_weapons_own_pose_and_kicks() {
    let bare = with(knife(), |knife| {
        without(&mut knife["primary"]["steps"][0], "view");
    });
    let mut rig = MeleeRig::quick(bare);
    rig.tick_for(30);
    rig.frame(0.0);
    let frames = rig.play(Press::Quick, STAB);
    assert_eq!(knife_frames(&frames), STAB as usize);
    for frame in &frames {
        assert_eq!(knife_view(frame).unwrap().0, "knife_idle");
        assert_eq!(frame.kick, 0.0, "not the gun");
    }
    let kick = frames[0].quick.as_ref().unwrap().kick;
    assert!((kick - 0.05).abs() < 1.0e-4);
    let after = rig.play(Press::Nothing, 1);
    assert_eq!(after[0].quick, None);
}

#[test]
fn a_weapon_can_stay_up_beside_a_quick_melee() {
    let still = with(rifle(), |rifle| {
        rifle["viewmodelMotion"]["quickMelee"] = json!(false);
    });
    let mut rig = MeleeRig::new(&[("rifle", still)], Some(("knife", knife())));
    let frames = rig.play(Press::Quick, STAB);
    assert_eq!(knife_frames(&frames), STAB as usize);
    assert!(frames.iter().all(|frame| frame.down == 0.0));
}

#[test]
fn a_quick_swing_never_plays_the_fire_clip_of_the_weapon_in_hand() {
    let mut rig = MeleeRig::quick(with(knife(), |knife| {
        without(&mut knife["primary"]["steps"][0], "body");
    }));
    let frames = rig.play(Press::Quick, STAB + 6);
    let bodies = frames.iter().map(|frame| frame.body.unwrap().0);
    assert!(bodies.into_iter().all(|clip| clip == "rifle_rest"));
}

#[test]
fn frames_of_a_quick_melee_allocate_nothing() {
    for (knife, then) in [(knife(), Press::Nothing), (charged_knife(), Press::Release)] {
        let mut rig = MeleeRig::quick(knife);
        // Once through everything it starts.
        rig.play(Press::Quick, 30);
        rig.play(then, STAB + 30);
        rig.tick(Press::Quick);
        rig.rig.present_at(0.0);
        let probe = AllocSnapshot::arm();
        for part in 1..10 {
            rig.rig.present_at(part as f32 / 10.0);
        }
        assert_eq!(probe.allocs_since(), 0);
        assert!(rig.frame(1.0).quick.is_some());
    }
}
