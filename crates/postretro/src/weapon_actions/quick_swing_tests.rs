// A quick-melee swing over the weapon in hand: which of the two the first-person view
// draws on every frame, and in what pose.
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

/// Every frame draws the rifle at rest or the knife in its stab, each on its own model.
#[track_caller]
fn assert_whole(frames: &[Frame]) {
    for (tick, frame) in frames.iter().enumerate() {
        let drawn = (frame.model.as_deref().unwrap(), frame.view.unwrap().0);
        assert!(
            [
                (RIFLE_VIEW, "rifle_rest"),
                (RIFLE_VIEW, "rifle_shot"),
                (RIFLE_VIEW, "rifle_load"),
                (KNIFE_VIEW, "stab")
            ]
            .contains(&drawn),
            "frame {tick}: {drawn:?}"
        );
    }
}

fn knife_frames(frames: &[Frame]) -> usize {
    let drawn = frames.iter().map(|frame| frame.model.as_deref());
    drawn.filter(|model| *model == Some(KNIFE_VIEW)).count()
}

#[test]
fn a_quick_swing_draws_the_quick_weapon_to_its_end_and_then_the_one_in_hand() {
    let mut rig = MeleeRig::quick(knife());
    rig.tick_for(30);
    let before = rig.frame(0.0);
    assert_eq!(before.model.as_deref(), Some(RIFLE_VIEW));
    let swung = rig.play(Press::Quick, STAB);
    assert_whole(&swung);
    for (tick, frame) in swung.iter().enumerate() {
        assert_eq!(frame.model.as_deref(), Some(KNIFE_VIEW), "tick {tick}");
        assert!(at_tick(frame.view, "stab", tick as f32, STAB), "{frame:?}");
        assert!(at_tick(frame.body, "stab", tick as f32, STAB), "{frame:?}");
        assert_eq!(frame.kick, 0.0, "a stab with a clip kicks nothing");
    }
    let last = rig.frame(1.0);
    assert!(
        at_tick(last.view, "stab", 1.0, 1),
        "its last frame: {last:?}"
    );
    let after = rig.play(Press::Nothing, 30);
    assert_whole(&after);
    assert_eq!(knife_frames(&after), 0, "with no draw");
    assert!(after.iter().all(|frame| frame.weight == 1.0), "nor a fade");
}

#[test]
fn the_quick_weapon_is_drawn_in_its_own_placement() {
    let mut rig = MeleeRig::quick(knife());
    rig.play(Press::Quick, 2);
    let quick = rig.rig.weapons[1];
    assert_eq!(rig.drawn_weapon(), Some(quick));
    let registry = rig.rig.ctx.registry.borrow();
    let content = rig.rig.ctx.data_registry.borrow();
    let drawn = crate::viewmodel::asset::drawn_viewmodel(
        &registry,
        rig.rig.pawn,
        &content,
        None,
        rig.rig.actions.swing_in_view().quick,
    );
    let placement = drawn.unwrap().placement;
    assert_eq!(placement.offset.right, 0.4);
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
        assert_whole(&frames);
        assert_eq!(knife_frames(&frames), 9);
        frames = rig.play(press, 6);
        assert_eq!(knife_frames(&frames), 0, "{press:?}");
        assert_eq!(frames[0].view.unwrap().0, shows, "{press:?}");
    }
}

#[test]
fn a_quick_weapon_with_no_viewmodel_leaves_the_hand_drawn_and_kicks_it() {
    let bare = with(knife(), |knife| without(knife, "viewmodel"));
    let mut rig = MeleeRig::quick(bare);
    rig.tick_for(30);
    rig.frame(0.0);
    let frames = rig.play(Press::Quick, STAB + 4);
    assert_whole(&frames);
    assert_eq!(knife_frames(&frames), 0);
    assert!((frames[0].kick - 0.05).abs() < 1.0e-4, "{:?}", frames[0]);
    assert!(frames.windows(2).all(|pair| pair[1].kick < pair[0].kick));
    let shown = frames.iter().map(|frame| frame.body.unwrap().0);
    let stabs = shown.filter(|clip| *clip == "stab").count();
    assert_eq!(stabs, STAB as usize, "its body clip plays all the same");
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
    for frame in &frames {
        let drawn = (frame.model.as_deref(), frame.view.unwrap().0);
        assert_eq!(drawn, (Some(KNIFE_VIEW), "knife_idle"));
    }
    assert!((frames[0].kick - 0.05).abs() < 1.0e-4);
    let after = rig.play(Press::Nothing, 1);
    assert_eq!(after[0].model.as_deref(), Some(RIFLE_VIEW));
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
fn frames_of_a_swing_in_view_allocate_nothing() {
    let mut rig = MeleeRig::quick(knife());
    // Once through everything a swing starts.
    rig.play(Press::Quick, STAB + 30);
    rig.tick(Press::Quick);
    rig.rig.present_at(0.0);
    let probe = AllocSnapshot::arm();
    for part in 1..10 {
        rig.rig.present_at(part as f32 / 10.0);
    }
    assert_eq!(probe.allocs_since(), 0);
    let frame = rig.frame(1.0);
    assert_eq!(frame.model.as_deref(), Some(KNIFE_VIEW));
    assert!(at_tick(frame.view, "stab", 1.0, STAB), "{frame:?}");
}
